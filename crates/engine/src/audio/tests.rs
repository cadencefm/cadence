use super::*;
use crate::audio::engine::Engine;
use crate::audio::shared::{PackedRtEvent, ProjectPublication, Shared};
use cadence_core::dsp::{resample_stereo, EnvMode};
use cadence_core::mixer::{
    Channel, ChannelKind, ChannelRef, ChannelSend, EffectDevice, Mixer, MixerAutomation,
    MixerBreakpoint, MixerParamTarget,
};
use cadence_core::music::{pitch_midi, EndRule, TimeSignature, MAX_CHORD_TONES};
use cadence_core::rack::{
    drum_midi, module_sample_key, normalize_cable_amount, EnvModule, FilterMode, FilterModule,
    InPort, InstrumentParam, ModuleKind, ModuleKindTag, ModuleParam, NoiseColor, NoiseModule,
    OutModule, PatchCable, PitchTracking, RackModule, RackPatch, RackZone, SamplerModule,
    TriggerMode, VcaModule, VcoModule, VoiceMode, VoiceSettings, Waveform,
};
use cadence_core::sampler::{SampleData, SampleLoopMode, SampleMetadata};
use cadence_core::score::{
    LiveWindow, ModLane, ParamLock, ResolvedChordTone, ScoreEvent, ScoreInstrument, ValueMode,
};
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
enum TestPitch {
    Midi(u8),
    Degree { degree: i16, accidental: i8 },
}

impl TestPitch {
    fn midi(self, root_midi: u8, scale: &[i8]) -> u8 {
        match self {
            Self::Midi(m) => m.min(127),
            Self::Degree { degree, accidental } => {
                pitch_midi(root_midi, scale, degree, accidental, 0)
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ChordTone {
    pitch: TestPitch,
    velocity: f32,
    gate: f32,
}

#[derive(Clone)]
struct NoteEvent {
    step: u32,
    offset: f32,
    pitch: TestPitch,
    velocity: f32,
    gate: f32,
    chord: Vec<ChordTone>,
}

impl NoteEvent {
    fn degree(step: u32, degree: i16) -> Self {
        Self {
            step,
            offset: 0.0,
            pitch: TestPitch::Degree {
                degree,
                accidental: 0,
            },
            velocity: 0.85,
            gate: 1.0,
            chord: Vec::new(),
        }
    }

    fn midi(step: u32, midi: u8) -> Self {
        Self {
            step,
            offset: 0.0,
            pitch: TestPitch::Midi(midi),
            velocity: 0.85,
            gate: 1.0,
            chord: Vec::new(),
        }
    }

    fn with_velocity(mut self, velocity: f32) -> Self {
        self.velocity = velocity;
        self
    }

    fn with_gate(mut self, gate: f32) -> Self {
        self.gate = gate;
        self
    }

    fn with_offset(mut self, offset: f32) -> Self {
        self.offset = offset;
        self
    }

    fn with_chord(mut self, chord: Vec<ChordTone>) -> Self {
        self.chord = chord;
        self
    }
}

#[derive(Clone)]
struct TestInstrument {
    id: u64,
    name: String,
    rack: RackPatch,
    channel: u64,
}

#[derive(Clone)]
struct TestLane {
    id: u64,
    inst_id: u64,
    start_step: u32,
    length_steps: u32,
    pattern_steps: u32,
    events: Vec<NoteEvent>,
}

#[derive(Clone)]
struct TestProject {
    bpm: f64,
    bars: usize,
    root_midi: u8,
    scale: Vec<i8>,
    end: EndRule,
    mixer: Mixer,
    instruments: Vec<TestInstrument>,
    lanes: Vec<TestLane>,
    step_bpm: Vec<f64>,
}

impl TestProject {
    fn empty() -> Self {
        let mut mixer = Mixer::default();
        mixer.channels.clear();
        mixer.master.strip.gain = 1.0;
        Self {
            bpm: 128.0,
            bars: 16,
            root_midi: 62,
            scale: vec![0, 2, 3, 5, 7, 8, 10],
            end: EndRule::Continue,
            mixer,
            instruments: Vec::new(),
            lanes: Vec::new(),
            step_bpm: Vec::new(),
        }
    }

    fn compile(&self) -> Result<ScoreWindow> {
        let mut instruments = Vec::with_capacity(self.instruments.len());
        for ti in &self.instruments {
            let mut si = ScoreInstrument {
                id: ti.id,
                name: ti.name.clone(),
                rack: ti.rack.clone(),
                compiled_zones: Vec::new(),
                channel: ti.channel,
            };
            si.compile_zones()?;
            instruments.push(si);
        }
        let total_steps = self.bars.max(1) * 16;
        let mut buckets: Vec<Vec<ScoreEvent>> = vec![Vec::new(); total_steps];
        let mut required_ids = BTreeSet::new();

        for lane in &self.lanes {
            let Some(inst_idx) = instruments.iter().position(|i| i.id == lane.inst_id) else {
                continue;
            };
            let pat_len = lane.pattern_steps.max(1);
            for rel in 0..lane.length_steps {
                let abs = (lane.start_step + rel) as usize;
                if abs >= total_steps {
                    break;
                }
                let pat_step = rel % pat_len;
                for ev in lane.events.iter().filter(|e| e.step == pat_step) {
                    let midi = ev.pitch.midi(self.root_midi, &self.scale);
                    let mut chord = [ResolvedChordTone::default(); MAX_CHORD_TONES];
                    let chord_len = ev.chord.len().min(MAX_CHORD_TONES);
                    for (ci, ct) in ev.chord.iter().take(MAX_CHORD_TONES).enumerate() {
                        chord[ci] = ResolvedChordTone {
                            midi: ct.pitch.midi(self.root_midi, &self.scale),
                            velocity: ct.velocity,
                            gate: ct.gate,
                        };
                    }
                    buckets[abs].push(ScoreEvent {
                        inst_idx: inst_idx as u8,
                        lane_id: Some(lane.id),
                        offset: ev.offset,
                        midi,
                        velocity: ev.velocity,
                        gate: ev.gate,
                        chord,
                        chord_len: chord_len as u8,
                        lock_start: 0,
                        lock_len: 0,
                    });
                    required_ids.insert(lane.inst_id);
                }
            }
        }

        let mut events = Vec::new();
        let mut step_ranges = Vec::with_capacity(total_steps);
        for bucket in &mut buckets {
            bucket.sort_by(|a, b| {
                a.offset
                    .total_cmp(&b.offset)
                    .then_with(|| a.inst_idx.cmp(&b.inst_idx))
                    .then_with(|| a.midi.cmp(&b.midi))
            });
            let start = events.len() as u32;
            events.append(bucket);
            let end = events.len() as u32;
            step_ranges.push((start, end));
        }

        let score = ScoreWindow {
            title: String::new(),
            bpm: self.bpm,
            time_signature: TimeSignature::COMMON,
            root_midi: self.root_midi,
            scale: self.scale.clone(),
            bars: self.bars.max(1),
            end_rule: self.end,
            live_window: None,
            instruments,
            mixer: self.mixer.clone(),
            events,
            step_ranges,
            step_bpm: self.step_bpm.clone(),
            locks: Vec::new(),
            mod_lanes: Vec::new(),
            required_instrument_ids: required_ids.into_iter().collect(),
        };
        score.validate()?;
        Ok(score)
    }
}

fn measure_bars(
    score: &ScoreWindow,
    samples: SampleBank,
    bars: u32,
    sample_rate: u32,
) -> Result<RenderReport> {
    let steps = u64::from(bars) * score.time_signature.steps_per_bar() as u64;
    render_schedule_measure(&[(0, score)], 0, steps, samples, sample_rate)
}

fn note(step: u32, degree: i16) -> NoteEvent {
    NoteEvent::degree(step, degree)
        .with_velocity(0.85)
        .with_gate(0.5)
}

fn all_notes(len: u32, degree: i16) -> Vec<NoteEvent> {
    (0..len).map(|step| note(step, degree)).collect()
}

fn rack_project(length_steps: u32, events: Vec<NoteEvent>, rack: RackPatch) -> TestProject {
    let mut p = TestProject::empty();
    p.bpm = 120.0;
    p.bars = 2;
    p.end = EndRule::Loop;
    p.mixer
        .channels
        .push(Channel::new(1, ChannelKind::Audio, "Lead"));
    p.instruments.push(TestInstrument {
        id: 1,
        name: "Lead".into(),
        rack,
        channel: 1,
    });
    p.lanes.push(TestLane {
        id: 1,
        inst_id: 1,
        start_step: 0,
        length_steps: 32,
        pattern_steps: length_steps,
        events,
    });
    p
}

/// Mutate `Amp Env` (module 4) on `RackPatch::default_synth()` or `RackPatch::default_sampler()`.
fn amp_env_mut(rack: &mut RackPatch) -> &mut EnvModule {
    match &mut rack.zones[0]
        .module_mut(4)
        .expect("default rack amp env module 4")
        .kind
    {
        ModuleKind::Env(env) => env,
        other => panic!("expected Env at module 4, got {other:?}"),
    }
}

/// Mutate `Filter` (module 2) on `RackPatch::default_synth()` or `RackPatch::default_sampler()`.
fn filter_mut(rack: &mut RackPatch) -> &mut FilterModule {
    match &mut rack.zones[0]
        .module_mut(2)
        .expect("default rack filter module 2")
        .kind
    {
        ModuleKind::Filter(flt) => flt,
        other => panic!("expected Filter at module 2, got {other:?}"),
    }
}

/// Mutate `Sampler` (module 1) on `RackPatch::default_sampler()`.
fn sampler_mut(rack: &mut RackPatch) -> &mut SamplerModule {
    match &mut rack.zones[0]
        .module_mut(1)
        .expect("default sampler module 1")
        .kind
    {
        ModuleKind::Sampler(smp) => smp,
        other => panic!("expected Sampler at module 1, got {other:?}"),
    }
}

/// Mutate `Out` on a zone (module 5 for `default_sampler`, module 6 for `default_synth`).
fn out_mut(rack: &mut RackPatch, module_id: u16) -> &mut OutModule {
    match &mut rack.zones[0]
        .module_mut(module_id)
        .expect("out module")
        .kind
    {
        ModuleKind::Out(out) => out,
        other => panic!("expected Out at module {module_id}, got {other:?}"),
    }
}

fn synthetic_sample(frames: usize, sample_rate: u32, freq_hz: f64) -> Arc<SampleData> {
    let left: Box<[f32]> = (0..frames)
        .map(|i| (std::f64::consts::TAU * freq_hz * i as f64 / f64::from(sample_rate)).sin() as f32)
        .collect::<Vec<_>>()
        .into_boxed_slice();
    Arc::new(SampleData {
        path_label: "./test.wav".into(),
        resolved_path: std::path::PathBuf::from("test.wav"),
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

fn wait_until(pred: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !pred() {
        assert!(Instant::now() < deadline, "timed out waiting for engine");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn offline_render_is_deterministic_and_produces_non_silent_wav() {
    let fx = crate::test_fixtures::kitchen_sink_fixture(24_000);
    let (r1, pcm1) =
        render_schedule_pcm(&[(0, &fx.score)], 0, 2 * 16, fx.samples.clone(), 24_000).unwrap();
    let (r2, pcm2) =
        render_schedule_pcm(&[(0, &fx.score)], 0, 2 * 16, fx.samples.clone(), 24_000).unwrap();
    assert_eq!(pcm1, pcm2);
    assert_eq!(r1, r2);
    assert!(r1.output.peak[0] > 0.05);
    assert!(r1.output.rms[0] > 0.01);

    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("kitchen_sink.wav");
    render_graph_project(&fx.project, fx.samples, &wav, 24_000).unwrap();
    let reader = hound::WavReader::open(&wav).unwrap();
    assert_eq!(reader.spec().sample_rate, 24_000);
    assert_eq!(reader.spec().channels, 2);
}

#[test]
fn sub_step_frame_scheduler_fires_events_at_exact_fractional_offsets() {
    // 120 BPM @ 16 kHz -> 16th step = 0.125 s = exactly 2000 frames!
    let sr = 16_000_u32;
    let mut rack = RackPatch::default_synth();
    {
        let env = amp_env_mut(&mut rack);
        env.attack_ms = 0.2;
        env.decay_ms = 25.0;
        env.sustain = 0.0;
        env.release_ms = 10.0;
    }
    let mut score = rack_project(16, Vec::new(), rack).compile().unwrap();

    // Inject two sub-step hits into step 0: offset 0.0 (frame 0) and offset 0.5 (frame 1000).
    let make_ev = |offset: f32, midi: u8| ScoreEvent {
        inst_idx: 0,
        lane_id: Some(1),
        offset,
        midi,
        velocity: 0.9,
        gate: 0.2,
        chord: Default::default(),
        chord_len: 0,
        lock_start: 0,
        lock_len: 0,
    };
    score.events = vec![make_ev(0.0, 60), make_ev(0.5, 72)];
    score.step_ranges[0] = (0, 2);

    let (_, pcm) = render_schedule_pcm(&[(0, &score)], 0, 2, Vec::new(), sr).unwrap();
    // Measure energy in windows around frame 0 (5..350), quiet gap (750..990), and frame 1000 (1005..1350).
    let rms = |start_frame: usize, end_frame: usize| -> f64 {
        let mut sum = 0.0;
        for frame in &pcm[start_frame..end_frame] {
            let l = f64::from(frame[0]) / 32768.0;
            sum += l * l;
        }
        (sum / (end_frame - start_frame) as f64).sqrt()
    };
    let hit1 = rms(5, 350);
    let mid_gap = rms(750, 990);
    let hit2 = rms(1005, 1350);
    assert!(hit1 > 0.02, "first hit at frame 0 must sound: {hit1}");
    assert!(
        hit2 > mid_gap * 2.0 && hit2 > 0.02,
        "sub-step hit at offset 0.5 (frame 1000) must fire cleanly: mid_gap={mid_gap}, hit2={hit2}"
    );
}

#[test]
fn silent_runtime_handles_transport_live_jam_notes_audition_and_score_hotswap() {
    let mut rack = RackPatch::default_synth();
    rack.zones[0].voice.voice_mode = VoiceMode::Poly;
    let score = rack_project(16, all_notes(16, 1), rack).compile().unwrap();
    let rt = AudioRuntime::start_with_samples(score.clone(), Vec::new(), true).unwrap();

    // Live Jam NoteOn produces audio even while transport is stopped!
    let inst_id = score.instruments[0].id;
    assert!(rt.live_note_on_instrument(inst_id, 64, 0.9, true, None));
    wait_until(|| rt.snapshot().peak > 0.02);
    assert!(rt.live_note_off_instrument(inst_id, 64));

    // Audition preview_rack & preview_sample work cleanly while stopped!
    rt.preview_rack(RackPatch::acid_303(), 48, 0.95).unwrap();
    wait_until(|| rt.snapshot().peak > 0.02);
    let sample = synthetic_sample(4800, 48_000, 440.0);
    rt.preview_sample(sample);
    wait_until(|| rt.snapshot().peak > 0.02);

    // Transport Play advances absolute_step and next_step monotonically.
    assert!(rt.transport(TransportIntent::Play { playing: true }));
    wait_until(|| {
        let s = rt.snapshot();
        s.playing && s.next_step >= 2
    });

    // Seek moves transport without error.
    assert!(rt.transport(TransportIntent::Seek { step: 12 }));
    wait_until(|| rt.snapshot().absolute_step >= 12);

    // Hot-swap score while running.
    assert!((rt.active_bpm() - 120.0).abs() < 1e-6);
    let mut next = score;
    next.bpm = 140.0;
    rt.replace_project(next).unwrap();
    wait_until(|| (rt.active_bpm() - 140.0).abs() < 1e-6);
    assert!(rt.transport(TransportIntent::Reset { step: 0 }));
    wait_until(|| {
        let s = rt.snapshot();
        !s.playing && s.absolute_step == 0
    });
}

#[test]
fn polyphonic_chords_and_channel_send_delay_render_cleanly() {
    let chord_step = note(0, 1).with_chord(vec![
        ChordTone {
            pitch: TestPitch::Degree {
                degree: 3,
                accidental: 0,
            },
            velocity: 0.7,
            gate: 0.5,
        },
        ChordTone {
            pitch: TestPitch::Degree {
                degree: 5,
                accidental: 0,
            },
            velocity: 0.7,
            gate: 0.5,
        },
    ]);
    let mut p = rack_project(4, vec![chord_step], RackPatch::default_synth());
    let mut ret = Channel::new(2, ChannelKind::Return, "Echo");
    ret.inserts.push(EffectDevice::delay(1));
    p.mixer.channels.push(ret);
    p.mixer.channels[0].sends.push(ChannelSend {
        target: 2,
        amount: 0.0,
        pre_fader: false,
    });
    p.mixer.automations.push(MixerAutomation {
        target: MixerParamTarget::Send {
            channel: ChannelRef::Channel(1),
            target: 2,
        },
        mode: ValueMode::Hold,
        points: vec![
            MixerBreakpoint {
                step: 0,
                value: 0.65,
            },
            MixerBreakpoint {
                step: 8,
                value: 0.0,
            },
        ],
    });

    let score = p.compile().unwrap();
    let report = measure_bars(&score, Vec::new(), 1, 24_000).unwrap();
    assert!(report.output.peak[0] > 0.05);
    assert!(
        report
            .channels
            .iter()
            .any(|c| c.channel == ChannelRef::Channel(2) && c.output_peak_hold[0] > 0.01),
        "return delay must receive modulated Channel.sends audio"
    );
}

#[test]
fn live_window_stop_at_halts_engine_and_mono_legato_retargets_single_voice() {
    let mut rack = RackPatch::default_synth();
    rack.zones[0].voice.voice_mode = VoiceMode::Mono;
    rack.zones[0].voice.legato = true;
    let mut score = rack_project(
        4,
        vec![note(0, 1), note(1, 3), note(2, 5), note(3, 7)],
        rack,
    )
    .compile()
    .unwrap();
    score.live_window = Some(LiveWindow {
        start: 0,
        end: 32,
        stop_at: Some(4),
    });
    let shared = Shared::new_arc();
    shared.ctrl.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score, Vec::new(), 16_000, Arc::clone(&shared));
    // 4 steps at 120 BPM @ 16 kHz = 8000 frames; run 10000 frames.
    for _ in 0..10_000 {
        engine.next_frame();
    }
    assert!(
        !shared.ctrl.playing.load(Ordering::Acquire),
        "live_window.stop_at must stop transport cleanly"
    );
    assert_eq!(engine.play_step(), 4);
    let active_held = engine
        .voices()
        .iter()
        .filter(|v| v.active && !v.is_releasing())
        .count();
    assert!(active_held <= 1, "mono mode keeps at most one held voice");
}

fn make_kick_zone(id: u16, midi: u8) -> RackZone {
    RackZone {
        id,
        name: "BD".into(),
        low_midi: midi,
        high_midi: midi,
        root_midi: midi,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: 0.0,
        pan: 0.0,
        choke_group: None,
        choke_scope_id: None,
        voice: VoiceSettings {
            pitch_tracking: PitchTracking::Fixed,
            ..VoiceSettings::default()
        },
        modules: vec![
            RackModule::new(
                1,
                "Body",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    level: 0.9,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                2,
                "Pitch Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::HoldDecay,
                    attack_ms: 0.2,
                    hold_ms: 0.0,
                    decay_ms: 45.0,
                    sustain: 0.0,
                    release_ms: 20.0,
                    trigger_mode: TriggerMode::OneShot,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                }),
            ),
            RackModule::new(
                3,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::HoldDecay,
                    attack_ms: 0.3,
                    hold_ms: 0.0,
                    decay_ms: 240.0,
                    sustain: 0.0,
                    release_ms: 40.0,
                    trigger_mode: TriggerMode::OneShot,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                }),
            ),
            RackModule::new(4, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        cables: vec![
            PatchCable::new(1, 2, 1, InPort::PitchCv, 28.0),
            PatchCable::new(2, 1, 4, InPort::In, 1.0),
            PatchCable::new(3, 3, 4, InPort::Cv, 1.0),
            PatchCable::new(4, 4, 5, InPort::In, 1.0),
        ],
    }
}

fn make_snare_zone(id: u16, midi: u8) -> RackZone {
    RackZone {
        id,
        name: "SD".into(),
        low_midi: midi,
        high_midi: midi,
        root_midi: 55,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: 0.0,
        pan: 0.0,
        choke_group: None,
        choke_scope_id: None,
        voice: VoiceSettings {
            pitch_tracking: PitchTracking::Fixed,
            ..VoiceSettings::default()
        },
        modules: vec![
            RackModule::new(
                1,
                "Tone",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Triangle,
                    level: 0.5,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                2,
                "Noise",
                ModuleKind::Noise(NoiseModule {
                    color: NoiseColor::White,
                    highpass_hz: 1_200.0,
                    lowpass_hz: 14_000.0,
                    level: 0.75,
                }),
            ),
            RackModule::new(
                3,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::HoldDecay,
                    attack_ms: 0.3,
                    hold_ms: 0.0,
                    decay_ms: 150.0,
                    sustain: 0.0,
                    release_ms: 40.0,
                    trigger_mode: TriggerMode::OneShot,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                }),
            ),
            RackModule::new(4, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        cables: vec![
            PatchCable::new(1, 1, 4, InPort::In, 1.0),
            PatchCable::new(2, 2, 4, InPort::In, 1.0),
            PatchCable::new(3, 3, 4, InPort::Cv, 1.0),
            PatchCable::new(4, 4, 5, InPort::In, 1.0),
        ],
    }
}

fn make_hat_zone(id: u16, name: &str, midi: u8, choke: Option<u8>, decay_ms: f32) -> RackZone {
    RackZone {
        id,
        name: name.into(),
        low_midi: midi,
        high_midi: midi,
        root_midi: 72,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: 0.0,
        pan: 0.0,
        choke_group: choke,
        choke_scope_id: None,
        voice: VoiceSettings {
            pitch_tracking: PitchTracking::Fixed,
            ..VoiceSettings::default()
        },
        modules: vec![
            RackModule::new(
                1,
                "Noise",
                ModuleKind::Noise(NoiseModule {
                    color: NoiseColor::White,
                    highpass_hz: 6_500.0,
                    lowpass_hz: 18_000.0,
                    level: 0.85,
                }),
            ),
            RackModule::new(
                2,
                "HPF",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::HighPass,
                    cutoff_hz: 7_500.0,
                    resonance: 0.1,
                    drive: 0.0,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                    ..FilterModule::default()
                }),
            ),
            RackModule::new(
                3,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::HoldDecay,
                    attack_ms: 0.2,
                    hold_ms: 0.0,
                    decay_ms,
                    sustain: 0.0,
                    release_ms: 20.0,
                    trigger_mode: TriggerMode::OneShot,
                    delay_ms: 0.0,
                    bursts: 1,
                    burst_spacing_ms: 10.0,
                }),
            ),
            RackModule::new(4, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        cables: vec![
            PatchCable::new(1, 1, 2, InPort::In, 1.0),
            PatchCable::new(2, 2, 4, InPort::In, 1.0),
            PatchCable::new(3, 3, 4, InPort::Cv, 1.0),
            PatchCable::new(4, 4, 5, InPort::In, 1.0),
        ],
    }
}

#[test]
fn acid_303_accent_and_split_kit_with_hat_choke_render_cleanly() {
    // 1. Verify AcidLowPass accented hit is brighter/hotter than unaccented hit.
    let mut acid = RackPatch::acid_303();
    {
        let flt = filter_mut(&mut acid);
        flt.cutoff_hz = 260.0;
        flt.resonance = 0.72;
        flt.drive = 0.55;
        flt.vel_amount = 2.8;
    }
    let render_single = |vel: f32| -> f64 {
        let s = note(0, 1).with_velocity(vel);
        let p = rack_project(4, vec![s], acid.clone());
        let score = p.compile().unwrap();
        let report = measure_bars(&score, Vec::new(), 1, 24_000).unwrap();
        report.output.peak[0]
    };
    let soft = render_single(0.45);
    let accent = render_single(0.98);
    assert!(
        accent > soft * 1.8,
        "Acid accented hit ({accent}) should punch noticeably harder than soft ({soft})"
    );

    // 2. Verify multi-zone Split Kit renders drums AND closed hat actually chokes open hat.
    let kit = RackPatch {
        kit_name: "Test Kit".into(),
        zones: vec![
            make_kick_zone(1, drum_midi::BD),
            make_snare_zone(2, drum_midi::SD),
            make_hat_zone(3, "CH", drum_midi::CH, Some(1), 40.0),
            make_hat_zone(4, "OH", drum_midi::OH, Some(1), 800.0),
        ],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
    };
    kit.validate().unwrap();

    let build_kit_project = |events: Vec<NoteEvent>| -> TestProject {
        let mut project = TestProject::empty();
        project.bpm = 128.0;
        project.bars = 1;
        project.root_midi = drum_midi::BD; // C2 = 36
        project.scale = (0..12).collect(); // chromatic so degrees map directly to kit pads
        project
            .mixer
            .channels
            .push(Channel::new(1, ChannelKind::Audio, "Drums"));
        project.instruments.push(TestInstrument {
            id: 1,
            name: "Test Kit".into(),
            rack: kit.clone(),
            channel: 1,
        });
        project.lanes.push(TestLane {
            id: 1,
            inst_id: 1,
            start_step: 0,
            length_steps: 16,
            pattern_steps: 16,
            events,
        });
        project
    };

    // Full beat with BD, OH, CH (choking OH), SD.
    let events = vec![
        note(0, 1),  // BD (36)
        note(1, 11), // OH (46)
        note(2, 7),  // CH (42, choke group 1)
        note(4, 3),  // SD (38)
    ];
    let score = build_kit_project(events).compile().unwrap();
    let report = measure_bars(&score, Vec::new(), 1, 24_000).unwrap();
    assert!(
        report.output.peak[0] > 0.15,
        "Split Kit must render audible punch (peak={})",
        report.output.peak[0]
    );
    assert!(report.output.peak[0].is_finite());

    // Directly verify choke group 1 silences OH tail after CH triggers!
    let oh_only = vec![note(0, 11)]; // OH at step 0
    let mut oh_choked = oh_only.clone();
    oh_choked.push(note(1, 7)); // CH at step 1 chokes OH (128 BPM -> 1 step = ~117 ms)

    let sr = 24_000u32;
    let (_, pcm_ring) = render_schedule_pcm(
        &[(0, &build_kit_project(oh_only).compile().unwrap())],
        0,
        8,
        Vec::new(),
        sr,
    )
    .unwrap();
    let (_, pcm_choked) = render_schedule_pcm(
        &[(0, &build_kit_project(oh_choked).compile().unwrap())],
        0,
        8,
        Vec::new(),
        sr,
    )
    .unwrap();
    // Inspect window from ~210..375 ms: CH (triggered at ~117 ms, 40 ms decay) is finished and OH was choked,
    // whereas unchoked OH (800 ms decay) still has strong energy!
    let win_rms = |pcm: &[[i16; 2]]| -> f64 {
        let start = 5_000;
        let end = 9_000.min(pcm.len());
        let sum: f64 = pcm[start..end]
            .iter()
            .map(|f| (f64::from(f[0]) / 32768.0).powi(2))
            .sum();
        (sum / (end - start) as f64).sqrt()
    };
    let unchoked_tail = win_rms(&pcm_ring);
    let choked_tail = win_rms(&pcm_choked);
    assert!(
        unchoked_tail > 0.003 && choked_tail < unchoked_tail * 0.1,
        "CH must choke OH in choke group 1: unchoked_tail={unchoked_tail}, choked_tail={choked_tail}"
    );
}

#[test]
fn unity_master_output_has_no_hidden_tanh_attenuation() {
    // A 0.50-amplitude sample panned hard Left with Master gain 1.0 renders at exact 0.50 peak.
    let sr = 24_000u32;
    let frames = 4800;
    let left: Box<[f32]> = (0..frames)
        .map(|i| 0.5 * (std::f64::consts::TAU * 200.0 * i as f64 / f64::from(sr)).sin() as f32)
        .collect::<Vec<_>>()
        .into_boxed_slice();
    let sample = Arc::new(SampleData {
        path_label: "./sine.wav".into(),
        resolved_path: std::path::PathBuf::from("sine.wav"),
        name: "sine".into(),
        sample_rate: sr,
        channels: 1,
        frames,
        left,
        right: None,
        peaks: vec![(-0.5, 0.5); 64].into_boxed_slice(),
        meta: SampleMetadata::default(),
    });
    let mut p = TestProject::empty();
    p.bpm = 120.0;
    p.bars = 1;
    p.root_midi = 60;
    p.mixer.master.strip.gain = 1.0;
    p.mixer
        .channels
        .push(Channel::new(1, ChannelKind::Audio, "Ref"));
    let hit = note(0, 1).with_velocity(1.0).with_gate(4.0);
    let mut rack = RackPatch::default_sampler();
    {
        let smp = sampler_mut(&mut rack);
        smp.path = Some("./sine.wav".into());
        smp.root_midi = 60;
        smp.one_shot = false;
    }
    {
        let flt = filter_mut(&mut rack);
        flt.cutoff_hz = 20_000.0;
        flt.resonance = 0.0;
    }
    {
        let env = amp_env_mut(&mut rack);
        // Smooth 20 ms onset (4 full cycles of 200 Hz sine) avoids causal step overshoot
        // through Out's 12 Hz DcBlocker while hitting exact 1.0 steady-state sustain.
        env.attack_ms = 20.0;
        env.decay_ms = 1.0;
        env.sustain = 1.0;
    }
    out_mut(&mut rack, 5).pan = -1.0; // pan_mono_equal_power(-1.0) = [1.0, 0.0]

    p.instruments.push(TestInstrument {
        id: 1,
        name: "RefSmp".into(),
        rack,
        channel: 1,
    });
    p.lanes.push(TestLane {
        id: 1,
        inst_id: 1,
        start_step: 0,
        length_steps: 16,
        pattern_steps: 4,
        events: vec![hit],
    });

    let score = p.compile().unwrap();
    let key = module_sample_key(1, 1, 1);
    let report = measure_bars(&score, vec![(key, sample)], 1, sr).unwrap();
    assert!(
        (report.output.peak[0] - 0.5).abs() < 0.01,
        "expected linear unity Master peak ~0.50, got {}",
        report.output.peak[0]
    );
    assert!(
        report.output.peak[1] < 1e-4,
        "hard-left pan must keep R silent"
    );
}

#[test]
fn multizone_rack_survives_live_edit_unclamped_gain_choke_and_filter_isolation() {
    let sr = 24_000u32;
    let sample = synthetic_sample(48_000, sr, 440.0);

    // Build multi-zone Rack with:
    // - Zone 1: Sample pad at MIDI 60 (choke group 1, pan -1.0, gain_db 0.0, coarse +24 st + fine 75 c)
    // - Zone 2: Layered Sample pad at MIDI 60 (choke group 1, pan +1.0, gain_db +6.0)
    // - Zone 3: HighPass Noise/Filter hat zone at MIDI 42 (cutoff 7500 Hz)
    let mut z1 = RackZone::sample_pad(1, "LayerL", 60, "./test.wav");
    z1.choke_group = Some(1);
    z1.pan = -1.0;
    if let Some(ModuleKind::Sampler(smp)) = z1.module_mut(1).map(|m| &mut m.kind) {
        smp.coarse_semitones = 24;
        smp.fine_cents = 75.0;
        smp.one_shot = true;
    }

    let mut z2 = RackZone::sample_pad(2, "LayerR", 60, "./test.wav");
    z2.choke_group = Some(1);
    z2.pan = 1.0;
    z2.gain_db = 6.0;
    if let Some(ModuleKind::Sampler(smp)) = z2.module_mut(1).map(|m| &mut m.kind) {
        smp.one_shot = true;
    }

    let z3 = make_hat_zone(3, "HatHPF", 42, Some(2), 180.0);

    let kit = RackPatch {
        kit_name: "TestKit".into(),
        zones: vec![z1, z2, z3],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 12.5,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
    };
    kit.validate().unwrap();

    let mut p = TestProject::empty();
    p.bpm = 120.0;
    p.bars = 1;
    p.root_midi = 60;
    p.mixer.master.strip.gain = 1.0;
    p.mixer
        .channels
        .push(Channel::new(1, ChannelKind::Audio, "Kit"));
    p.instruments.push(TestInstrument {
        id: 10,
        name: "Kit".into(),
        rack: kit,
        channel: 1,
    });
    let hit = note(0, 1).with_velocity(1.0).with_gate(4.0);
    p.lanes.push(TestLane {
        id: 1,
        inst_id: 10,
        start_step: 0,
        length_steps: 16,
        pattern_steps: 4,
        events: vec![hit],
    });

    let score = p.compile().unwrap();
    let bank = vec![
        (module_sample_key(10, 1, 1), Arc::clone(&sample)),
        (module_sample_key(10, 2, 1), Arc::clone(&sample)),
    ];
    let shared = Shared::new_arc();
    shared.ctrl.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score.clone(), bank, sr, Arc::clone(&shared));

    // Render 400 frames -> LayerL (L) and LayerR (R) ring together and LayerR (+6 dB) is ~2x LayerL.
    let mut peak_l = 0.0_f32;
    let mut peak_r = 0.0_f32;
    for _ in 0..400 {
        let f = engine.next_frame();
        peak_l = peak_l.max(f[0].abs());
        peak_r = peak_r.max(f[1].abs());
    }
    assert!(
        peak_l > 0.2,
        "LayerL must not be choked by LayerR: L={peak_l}"
    );
    assert!(
        peak_r > peak_l * 1.6,
        "LayerR +6dB gain_db must boost unclamped at vel=1.0: L={peak_l}, R={peak_r}"
    );

    // Sample zone 1 tune (24.75 + 12.5 = 37.25 st) preserves full combined pitch range.
    let z1_voice = engine
        .voices()
        .iter()
        .find(|v| v.active && v.track_id == 10 && v.zone_id == 1)
        .expect("LayerL voice active");
    let expected_ratio = 2.0_f64.powf(37.25 / 12.0);
    let actual_ratio = z1_voice
        .modular
        .sampler_step_ratio(1)
        .expect("sampler module 1 ratio");
    assert!(
        (actual_ratio - expected_ratio).abs() < 0.02,
        "expected ±48st + fine_cents carry ratio {expected_ratio}, got {actual_ratio}"
    );

    // Publishing a live score edit (lowering Rack bus cutoff to 300 Hz) preserves ringing
    // sample-zone voices and leaves internal HighPass zone filter cutoffs intact.
    let mut edited = score;
    edited.bpm = 128.0;
    edited.instruments[0].rack.cutoff_hz = 300.0;
    engine.publish_score_update(edited);
    engine.poll_controls();
    let surviving_layers = engine
        .voices()
        .iter()
        .filter(|v| v.active && v.track_id == 10 && (v.zone_id == 1 || v.zone_id == 2))
        .count();
    assert_eq!(
        surviving_layers, 2,
        "live edit must keep both Rack sample-zone voices alive"
    );

    // Triggering HatHPF (MIDI 42) while rack.cutoff_hz = 300 Hz keeps internal HPF cutoff >= 7000 Hz.
    assert!(shared.push_event_for_id(
        PackedRtEvent::LiveNoteOn {
            track_index: 0,
            midi: 42,
            velocity: 1.0,
            sustain: false,
        },
        10,
    ));
    engine.poll_controls();
    for _ in 0..32 {
        engine.next_frame();
    }
    let hat_voice = engine
        .voices()
        .iter()
        .find(|v| v.active && v.track_id == 10 && v.zone_id == 3)
        .expect("HatHPF voice active");
    let hat_cutoff = hat_voice
        .modular
        .module_filter_cutoff_hz(2)
        .expect("hat HPF cutoff");
    assert!(
        hat_cutoff >= 7000.0,
        "rack bus cutoff 300 Hz must not crush internal HPF zone cutoff, got {hat_cutoff}"
    );
}

#[test]
fn end_rule_stop_sub_step_ordering_bpm_phase_and_continue_clamp() {
    // 1. EndRule::Stop does not insert a 16th-note silence gap when Play resumes.
    let sr = 16_000u32;
    let mut p = rack_project(16, all_notes(16, 1), RackPatch::default_synth());
    p.bars = 1;
    p.lanes[0].length_steps = 16;
    p.end = EndRule::Stop;
    let score = p.compile().unwrap();
    let shared = Shared::new_arc();
    shared.ctrl.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));
    // 16 steps * 2000 frames = 32000 frames -> stops right at frame 32000.
    for _ in 0..32_005 {
        engine.next_frame();
    }
    assert!(!shared.ctrl.playing.load(Ordering::Acquire));
    assert_eq!(engine.play_step(), 0);
    // Resume playing -> step 0 fires on the first resumed frame.
    shared.ctrl.playing.store(true, Ordering::Release);
    engine.next_frame();
    assert_eq!(
        engine.play_step(),
        1,
        "resuming after EndRule::Stop must trigger step 0 immediately with zero silence gap"
    );

    // 2. offset=0.9999 on step 0 fires strictly before step 1 downbeat on a Mono synth.
    let mut mono = RackPatch::default_synth();
    mono.zones[0].voice.voice_mode = VoiceMode::Mono;
    mono.zones[0].voice.glide_ms = 0.0;
    mono.zones[0].voice.legato = false;
    let mut s_order = rack_project(16, Vec::new(), mono).compile().unwrap();
    let make_ev = |offset: f32, midi: u8| ScoreEvent {
        inst_idx: 0,
        lane_id: Some(1),
        offset,
        midi,
        velocity: 0.9,
        gate: 1.0,
        chord: Default::default(),
        chord_len: 0,
        lock_start: 0,
        lock_len: 0,
    };
    s_order.events = vec![make_ev(0.9999, 48), make_ev(0.0, 72)];
    s_order.step_ranges[0] = (0, 1);
    s_order.step_ranges[1] = (1, 2);
    let sh2 = Shared::new_arc();
    sh2.ctrl.playing.store(true, Ordering::Release);
    let mut eng2 = Engine::new(s_order, Vec::new(), sr, Arc::clone(&sh2));
    // Step 0 at frame 0 queues offset=0.9999 for frame 1999; step 1 downbeat fires at frame 2000.
    for _ in 0..2002 {
        eng2.next_frame();
    }
    let active_mono = eng2.voices().iter().filter(|v| v.active).count();
    assert_eq!(active_mono, 1, "mono synth keeps strictly 1 voice");
    let mono_voice = eng2.voices().iter().find(|v| v.active).unwrap();
    assert!(
        (mono_voice.modular.current_note_pitch() - 72.0).abs() < 0.01,
        "step 1 downbeat (MIDI 72) must land after step 0 offset=0.9999 (MIDI 48), got {}",
        mono_voice.modular.current_note_pitch()
    );

    // 3. validate_render_schedule when schedule[0].0 > start_step renders all requested steps.
    let late_score = rack_project(16, all_notes(16, 1), RackPatch::default_synth())
        .compile()
        .unwrap();
    let (rep_late, _) = render_schedule_pcm(&[(8, &late_score)], 0, 16, Vec::new(), sr).unwrap();
    assert_eq!(
        rep_late.frames,
        16 * 2000,
        "schedule[0].0 > start_step must still render all requested steps"
    );

    // 4. EndRule::Continue clamps automation at len - 1 instead of wrapping to 0.
    let mut tail_rack = RackPatch::default_synth();
    {
        let env = amp_env_mut(&mut tail_rack);
        env.release_ms = 800.0;
        env.sustain = 1.0;
    }
    let mut p_cont = rack_project(16, all_notes(16, 1), tail_rack);
    p_cont.bars = 1;
    p_cont.lanes[0].length_steps = 16;
    p_cont.end = EndRule::Continue;
    let mut s_cont = p_cont.compile().unwrap();
    s_cont
        .mixer
        .automations
        .push(cadence_core::mixer::MixerAutomation {
            target: cadence_core::mixer::MixerParamTarget::Channel {
                channel: ChannelRef::Channel(1),
                param: cadence_core::mixer::ChannelParam::Gain,
            },
            mode: ValueMode::Ramp,
            points: vec![
                cadence_core::mixer::MixerBreakpoint {
                    step: 0,
                    value: 0.0,
                },
                cadence_core::mixer::MixerBreakpoint {
                    step: 15,
                    value: 1.0,
                },
            ],
        });
    // Render steps 14..20 so notes from step 15 ring cleanly past arrangement end (step 16).
    let (_, pcm_past) = render_schedule_pcm(&[(0, &s_cont)], 14, 6, Vec::new(), sr).unwrap();
    // Inspect steps 17..19 (frames 6000..10000): automation holds end gain rather than wrapping to 0.
    let peak_past = pcm_past[6000..10_000]
        .iter()
        .flatten()
        .map(|s| s.unsigned_abs())
        .max()
        .unwrap_or(0);
    assert!(
        peak_past > 2000,
        "EndRule::Continue must hold end gain (1.0) past step 16 instead of wrapping to 0.0 (peak={peak_past})"
    );
}

#[test]
fn sampler_forward_loop_xfade_zero_loop_end_pingpong_and_long_oneshot() {
    let sr = 24_000u32;
    let key = module_sample_key(1, 1, 1);

    // 1. Forward loop with `loop_end == 0` loops full sample and `loop_xfade_ms > 0` wraps smoothly.
    let sample = synthetic_sample(2400, sr, 200.0); // exact 20 cycles in 2400 frames -> seamless loop
    let mut p = TestProject::empty();
    p.bpm = 120.0;
    p.bars = 2;
    p.root_midi = 60;
    p.mixer.master.strip.gain = 1.0;
    p.mixer
        .channels
        .push(Channel::new(1, ChannelKind::Audio, "Loop"));
    let hit = note(0, 1).with_velocity(1.0).with_gate(8.0);
    let mut rack = RackPatch::default_sampler();
    {
        let smp = sampler_mut(&mut rack);
        smp.path = Some("./test.wav".into());
        smp.sample_start = 0;
        smp.sample_end = 0;
        smp.loop_mode = SampleLoopMode::Forward;
        smp.loop_start = 0;
        smp.loop_end = 0; // Must default to `end` (2400), NOT collapse to 1!
        smp.loop_xfade_ms = 10.0;
        smp.one_shot = false;
    }
    {
        let env = amp_env_mut(&mut rack);
        env.attack_ms = 0.5;
        env.sustain = 1.0;
    }
    {
        let flt = filter_mut(&mut rack);
        flt.cutoff_hz = 20_000.0;
        flt.resonance = 0.0;
    }
    p.instruments.push(TestInstrument {
        id: 1,
        name: "LoopSmp".into(),
        rack: rack.clone(),
        channel: 1,
    });
    p.lanes.push(TestLane {
        id: 1,
        inst_id: 1,
        start_step: 0,
        length_steps: 32,
        pattern_steps: 16,
        events: vec![hit.clone()],
    });

    let score = p.compile().unwrap();
    let (_, pcm) =
        render_schedule_pcm(&[(0, &score)], 0, 8, vec![(key, Arc::clone(&sample))], sr).unwrap();
    // Measure max sample-to-sample delta across loop wrap regions (well after 0.5ms attack).
    let max_delta = pcm[200..pcm.len() - 400]
        .windows(2)
        .map(|w| (i32::from(w[1][0]) - i32::from(w[0][0])).abs())
        .max()
        .unwrap_or(0);
    // 200 Hz sine at 24 kHz has max step delta ~ 2*pi*200/24000 * amp ≈ 0.052 * amp (< 2000 i16).
    assert!(
        max_delta < 3000,
        "Forward loop xfade with loop_end=0 must stay click-free across wraps (max_delta={max_delta})"
    );

    // 2. PingPong with loop_end=0 and +12 st pitch shift stays finite, smooth, and oscillating.
    let mut pp_proj = p.clone();
    {
        let smp = sampler_mut(&mut pp_proj.instruments[0].rack);
        smp.loop_mode = SampleLoopMode::PingPong;
        smp.coarse_semitones = 12;
    }
    let pp_score = pp_proj.compile().unwrap();
    let (pp_rep, _) = render_schedule_pcm(
        &[(0, &pp_score)],
        0,
        8,
        vec![(key, Arc::clone(&sample))],
        sr,
    )
    .unwrap();
    assert!(pp_rep.output.rms[0] > 0.1 && pp_rep.output.peak[0].is_finite());

    // 3. One-shot sample longer than 12 seconds plays past 12 s to its true end.
    let long_sr = 8_000u32;
    let long_frames = long_sr as usize * 14; // 14 seconds
    let long_sample = synthetic_sample(long_frames, long_sr, 110.0);
    let mut long_proj = p;
    long_proj.bpm = 60.0; // 1 bar = 4 s -> 4 bars = 16 s
    long_proj.bars = 4;
    long_proj.lanes[0].length_steps = 64;
    long_proj.lanes[0].pattern_steps = 64;
    long_proj.lanes[0].events = vec![hit];
    let mut long_rack = RackPatch::default_sampler();
    {
        let smp = sampler_mut(&mut long_rack);
        smp.path = Some("./test.wav".into());
        smp.one_shot = true;
        smp.loop_mode = SampleLoopMode::Off;
    }
    {
        let env = amp_env_mut(&mut long_rack);
        env.attack_ms = 1.0;
        env.sustain = 1.0;
    }
    {
        let flt = filter_mut(&mut long_rack);
        flt.cutoff_hz = 20_000.0;
        flt.resonance = 0.0;
    }
    long_proj.instruments[0].rack = long_rack;
    let long_score = long_proj.compile().unwrap();
    let (_, long_pcm) = render_schedule_pcm(
        &[(0, &long_score)],
        0,
        64,
        vec![(key, long_sample)],
        long_sr,
    )
    .unwrap();
    // At t = 13.0 s (frame 104_000), the 14 s one-shot MUST still be playing!
    let at_13s_peak = long_pcm[104_000..104_800]
        .iter()
        .map(|f| f[0].unsigned_abs())
        .max()
        .unwrap_or(0);
    // At t = 15.0 s (frame 120_000), the 14 s one-shot MUST have terminated cleanly!
    let at_15s_peak = long_pcm[120_000..120_800]
        .iter()
        .map(|f| f[0].unsigned_abs())
        .max()
        .unwrap_or(0);
    assert!(
        at_13s_peak > 4000,
        "14 s one_shot sample must play past 12 s (at 13 s peak={at_13s_peak})"
    );
    assert!(
        at_15s_peak < 10,
        "14 s one_shot sample must finish cleanly after 14 s (at 15 s peak={at_15s_peak})"
    );
}

#[test]
fn render_report_records_float_channel_headroom_and_compressor_limiter_gr_stats() {
    use cadence_core::mixer::{CompressorPatch, DrivePatch, EffectKind, LimiterPatch};

    let mut p = TestProject::empty();
    p.bpm = 120.0;
    p.bars = 2; // 4 seconds (> 1.5s hold window) to prove session maxima never decay!
    p.mixer.master.strip.gain = 1.0;

    let comp_id = 101_u64;
    let lim_id = 102_u64;

    let mut hot_ch = Channel::new(1, ChannelKind::Audio, "HotLead");
    hot_ch.strip.gain = 1.0;
    hot_ch.inserts = vec![
        EffectDevice {
            id: 100,
            name: "Boost".into(),
            bypassed: false,
            kind: EffectKind::Drive(DrivePatch {
                drive: 0.4,
                tone_hz: 16_000.0,
                output_db: 6.0,
                mix: 1.0,
                ..DrivePatch::default()
            }),
        },
        EffectDevice {
            id: comp_id,
            name: "Lead Comp".into(),
            bypassed: false,
            kind: EffectKind::Compressor(CompressorPatch {
                threshold_db: -18.0,
                ratio: 6.0,
                attack_ms: 1.0,
                release_ms: 60.0,
                makeup_db: 14.0,
                mix: 1.0,
            }),
        },
    ];
    p.mixer.channels = vec![hot_ch];
    p.mixer.master.inserts = vec![EffectDevice {
        id: lim_id,
        name: "Master Limiter".into(),
        bypassed: false,
        kind: EffectKind::Limiter(LimiterPatch {
            ceiling_db: -1.5,
            input_drive_db: 4.0,
            release_ms: 60.0,
            mix: 1.0,
        }),
    }];
    let mut lead_rack = RackPatch::default_synth();
    {
        let env = amp_env_mut(&mut lead_rack);
        env.attack_ms = 1.0;
        env.sustain = 0.9;
    }
    p.instruments.push(TestInstrument {
        id: 1,
        name: "Lead".into(),
        rack: lead_rack,
        channel: 1,
    });
    // Loud hit on bar 1 only, followed by >2.5s of quiet/silence so 1.5s live hold decays!
    let events: Vec<NoteEvent> = (0..4u32)
        .map(|step| NoteEvent::degree(step, 1).with_velocity(1.0).with_gate(0.9))
        .collect();
    p.lanes.push(TestLane {
        id: 1,
        inst_id: 1,
        start_step: 0,
        length_steps: 32,
        pattern_steps: 32,
        events,
    });

    let score = p.compile().unwrap();
    let report = measure_bars(&score, Vec::new(), 2, 24_000).unwrap();

    // Channel report preserves session maxima even after >2.5s of silence at end of bar 2!
    let ch1 = report
        .channels
        .iter()
        .find(|c| c.channel == ChannelRef::Channel(1))
        .expect("ch1 report");
    let mst = report
        .channels
        .iter()
        .find(|c| c.channel == ChannelRef::Master)
        .expect("master report");
    assert!(
        ch1.output_peak_hold[0] > 1.0,
        "ch1 session output peak should exceed unity: {ch1:?}"
    );
    assert!(
        ch1.hot && !ch1.clipped,
        "internal float bus must be hot=true, clipped=false: {ch1:?}"
    );
    assert!(
        mst.hot && !mst.clipped,
        "Master Limiter tamed hot bus: master must be hot=true, clipped=false: {mst:?}"
    );
    assert!(
        mst.input_peak_hold[0] > 1.0 && mst.output_peak_hold[0] <= 0.86,
        "Master input > 1.0, output <= -1.5 dBFS ceiling: {mst:?}"
    );

    // Effect report captures accurate max_gr_db & avg_gr_db for BOTH Compressor and Limiter!
    let comp_rep = report
        .effects
        .iter()
        .find(|e| e.device_id == comp_id)
        .expect("compressor render effect report");
    let lim_rep = report
        .effects
        .iter()
        .find(|e| e.device_id == lim_id)
        .expect("limiter render effect report");
    assert_eq!(comp_rep.channel, ChannelRef::Channel(1));
    assert!(matches!(comp_rep.kind, EffectKind::Compressor(_)));
    assert!(
        comp_rep.max_gr_db > 2.0
            && comp_rep.avg_gr_db > 0.0
            && comp_rep.avg_gr_db <= comp_rep.max_gr_db,
        "compressor GR stats: {comp_rep:?}"
    );
    assert_eq!(lim_rep.channel, ChannelRef::Master);
    assert!(matches!(lim_rep.kind, EffectKind::Limiter(_)));
    assert!(
        lim_rep.max_gr_db > 2.0
            && lim_rep.avg_gr_db > 0.0
            && lim_rep.avg_gr_db <= lim_rep.max_gr_db,
        "limiter GR stats: {lim_rep:?}"
    );
}

#[test]
fn silent_runtime_audio_tap_ring_captures_live_stereo_and_stops_cleanly() {
    let fx = crate::test_fixtures::kitchen_sink_fixture(48_000);
    let rt = AudioRuntime::start_with_samples(fx.score, Vec::new(), true).unwrap();
    assert_eq!(rt.sample_rate(), 48_000);

    let tap = rt.tap_handle();

    // Disabled by default: draining must return zero frames even while playing.
    assert!(rt.transport(TransportIntent::Play { playing: true }));
    std::thread::sleep(Duration::from_millis(30));
    let mut buf = Vec::new();
    let dropped = tap.drain(&mut buf);
    assert_eq!(dropped, 0);
    assert!(
        buf.is_empty(),
        "disabled tap ring must produce zero frames, got {}",
        buf.len()
    );

    // Enable tap and capture live playing audio.
    tap.start();
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut total_dropped = 0u64;
    while buf.len() < 4_800 && Instant::now() < deadline {
        total_dropped += tap.drain(&mut buf);
        std::thread::sleep(Duration::from_millis(10));
    }
    tap.stop();
    assert!(
        buf.len() >= 4_800,
        "expected >= 4800 tapped stereo frames, got {}",
        buf.len()
    );
    assert_eq!(total_dropped, 0, "no frames should drop during brisk drain");
    let peak = buf
        .iter()
        .flat_map(|f| [f[0].abs(), f[1].abs()])
        .fold(0.0_f32, f32::max);
    assert!(
        peak > 0.01 && peak.is_finite(),
        "expected audible finite tapped signal, got peak={peak}"
    );

    // After stop + draining any in-flight block, no further frames accumulate.
    let mut tail = Vec::new();
    std::thread::sleep(Duration::from_millis(20));
    let _ = tap.drain(&mut tail);
    tail.clear();
    std::thread::sleep(Duration::from_millis(30));
    let _ = tap.drain(&mut tail);
    assert!(
        tail.is_empty(),
        "stopped tap ring must not accumulate further frames, got {}",
        tail.len()
    );
}

#[test]
fn resample_stereo_and_write_wav_16bit_preserve_pitch_and_clamping() {
    let src_sr = 48_000u32;
    let dst_sr = 24_000u32;
    let freq = 440.0_f64;
    let src: Vec<[f32; 2]> = (0..4_800)
        .map(|i| {
            let t = i as f64 / f64::from(src_sr);
            let s = (2.0 * std::f64::consts::PI * freq * t).sin() as f32 * 0.5;
            [s, -s]
        })
        .collect();
    let resampled = resample_stereo(&src, src_sr, dst_sr);
    assert_eq!(resampled.len(), 2_400);
    // Mid-window sample accuracy against analytical 440 Hz @ 24 kHz sine.
    let max_err = (200..2_200)
        .map(|i| {
            let t = i as f64 / f64::from(dst_sr);
            let expected = (2.0 * std::f64::consts::PI * freq * t).sin() as f32 * 0.5;
            (resampled[i][0] - expected)
                .abs()
                .max((resampled[i][1] + expected).abs())
        })
        .fold(0.0_f32, f32::max);
    assert!(
        max_err < 1e-3,
        "48k->24k sinc resampler error too high: {max_err}"
    );

    let dir = tempfile::tempdir().unwrap();
    let wav_path = dir.path().join("sub/tapped.wav");
    let report = write_stereo_wav_16bit(&wav_path, dst_sr, &resampled, true).unwrap();
    assert_eq!(report.frames, 2_400);
    assert!(report.peak[0] > 0.45 && report.peak[0] <= 0.52);
    let reader = hound::WavReader::open(&wav_path).unwrap();
    assert_eq!(reader.spec().sample_rate, dst_sr);
    assert_eq!(reader.spec().channels, 2);
    assert_eq!(reader.duration(), 2_400);
}

#[test]
fn plock_vs_modlane_precedence_across_module_cable_zone_and_rack_params() {
    let mut rack = RackPatch::default_sampler();
    {
        let smp = sampler_mut(&mut rack);
        smp.path = Some("./test.wav".into());
        smp.one_shot = true;
    }
    {
        let flt = filter_mut(&mut rack);
        flt.cutoff_hz = 16_000.0;
        flt.resonance = 0.1;
    }
    out_mut(&mut rack, 5).pan = -0.25;

    let mut p = TestProject::empty();
    p.bpm = 120.0;
    p.bars = 2;
    p.end = EndRule::Loop;
    p.mixer.master.strip.gain = 1.0;
    p.mixer
        .channels
        .push(Channel::new(1, ChannelKind::Audio, "Smp"));
    p.instruments.push(TestInstrument {
        id: 1,
        name: "Smp".into(),
        rack,
        channel: 1,
    });
    p.lanes.push(TestLane {
        id: 1,
        inst_id: 1,
        start_step: 0,
        length_steps: 32,
        pattern_steps: 4,
        events: vec![note(0, 1)],
    });

    let mut score = p.compile().unwrap();
    // Attach per-hit P-locks on Filter.Cutoff (~500 Hz) and Cable 1!
    let locks = [
        ParamLock {
            target: InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff,
            },
            value: ModuleParam::Cutoff.normalize(500.0),
        },
        ParamLock {
            target: InstrumentParam::Cable { zone: 1, cable: 1 },
            value: normalize_cable_amount(ModuleKindTag::Filter, InPort::In, 0.75),
        },
    ];
    for ev in &mut score.events {
        let start = score.locks.len() as u32;
        score.locks.extend_from_slice(&locks);
        ev.lock_start = start;
        ev.lock_len = locks.len() as u16;
    }

    // Continuous ModLanes trying to push Cutoff -> 12 kHz (must lose to P-lock!)
    // and Resonance -> 0.6 (unlocked -> must win!).
    let steps = score.step_ranges.len();
    score.mod_lanes = vec![
        ModLane {
            inst_idx: 0,
            target: InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff,
            },
            mode: ValueMode::Hold,
            values: vec![ModuleParam::Cutoff.normalize(12_000.0); steps],
        },
        ModLane {
            inst_idx: 0,
            target: InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Resonance,
            },
            mode: ValueMode::Hold,
            values: vec![ModuleParam::Resonance.normalize(0.6); steps],
        },
    ];
    score.validate().unwrap();
    let shared = Shared::new_arc();
    shared.ctrl.playing.store(true, Ordering::Release);
    let key = module_sample_key(1, 1, 1);
    let bank = vec![(key, synthetic_sample(24_000, 24_000, 220.0))];
    let mut engine = Engine::new(score, bank, 24_000, shared);
    // Run across multiple control blocks so both trigger and continuous modulation execute.
    for _ in 0..512 {
        engine.next_frame();
    }
    let active_voice = engine
        .voices()
        .iter()
        .find(|v| v.active)
        .expect("sampler voice active");

    // Locked Filter.Cutoff (~500 Hz) beats continuous ModLane (12 kHz) and Cable 1 is locked!
    assert!(
        active_voice.modular.is_cable_locked(1),
        "per-hit cable lock must be recorded on triggered voice"
    );
    assert!(
        !active_voice
            .modular
            .is_module_locked(2, ModuleParam::Resonance),
        "unlocked resonance must remain free for continuous ModLane"
    );
    let flt_cutoff = active_voice
        .modular
        .module_filter_cutoff_hz(2)
        .expect("filter cutoff");
    assert!(
        (flt_cutoff - 500.0).abs() < 5.0,
        "locked filter cutoff must stay ~500 Hz, got {flt_cutoff}"
    );
    // Unlocked Filter.Resonance tracks continuous ModLane (0.6)!
    let flt_params = active_voice
        .modular
        .module_target_params(2)
        .expect("filter target params");
    match flt_params {
        crate::modular_voice::ModuleParams::Filter(f) => {
            assert!(
                (f.resonance - 0.6).abs() < 1e-3,
                "unlocked resonance must track 0.6, got {}",
                f.resonance
            );
        }
        other => panic!("expected Filter params, got {other:?}"),
    }
    // Base Out.Pan (-0.25) untouched!
    match active_voice
        .modular
        .module_target_params(5)
        .expect("out params")
    {
        crate::modular_voice::ModuleParams::Out(o) => {
            assert!((o.pan + 0.25).abs() < 1e-6);
        }
        other => panic!("expected Out params, got {other:?}"),
    }
}

#[test]
fn callback_watchdog_overload_fades_silences_latches_and_recovers_on_play_and_reset() {
    use crate::audio::runtime::{
        overload_fade_frames, render_output_slice_with_elapsed, CallbackWatchdog,
    };
    use cadence_core::mixer::{DelayPatch, EffectKind, ReverbPatch};
    use cadence_core::runtime::{AudioErrorCode, AudioStreamStatus};

    let sr = 48_000u32;
    let frames = 512usize;
    let channels = 2usize;
    let budget = Duration::from_secs_f64(frames as f64 / f64::from(sr));

    let mut rack = RackPatch::default_synth();
    {
        let env = amp_env_mut(&mut rack);
        env.attack_ms = 1.0;
        env.sustain = 1.0;
        env.release_ms = 200.0;
    }
    let mut p = rack_project(16, all_notes(16, 1), rack);
    p.mixer.master.inserts.push(EffectDevice {
        id: 10,
        name: "Delay".into(),
        bypassed: false,
        kind: EffectKind::Delay(DelayPatch {
            mix: 0.4,
            feedback: 0.65,
            ..DelayPatch::default()
        }),
    });
    p.mixer.master.inserts.push(EffectDevice {
        id: 11,
        name: "Verb".into(),
        bypassed: false,
        kind: EffectKind::Reverb(ReverbPatch {
            mix: 0.45,
            decay_seconds: 2.0,
            ..ReverbPatch::default()
        }),
    });
    let score = p.compile().unwrap();

    let shared = Shared::new_arc();
    shared.ctrl.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));
    let mut watchdog = CallbackWatchdog::new();
    let mut buf = vec![0.0_f32; frames * channels];

    // Warm up normal callbacks under budget: audible output, running health, zero xruns.
    for _ in 0..4 {
        render_output_slice_with_elapsed(
            &mut engine,
            &mut watchdog,
            &shared,
            &mut buf,
            channels,
            sr,
            || budget.mul_f64(0.25),
        );
    }
    let warm_peak = buf.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    assert!(warm_peak > 0.05, "expected audible playback: {warm_peak}");
    let h = shared.read_health();
    assert_eq!(h.status, AudioStreamStatus::Running);
    assert_eq!(h.xrun_count, 0);
    assert!(!h.overloaded);
    assert_eq!(h.buffer_frames, frames as u32);
    assert!(h.cpu_load > 0.15 && h.peak_cpu_load >= h.cpu_load);

    // Four consecutive overruns followed by one normal block must NOT trip the circuit breaker.
    for _ in 0..4 {
        render_output_slice_with_elapsed(
            &mut engine,
            &mut watchdog,
            &shared,
            &mut buf,
            channels,
            sr,
            || budget.mul_f64(1.35),
        );
    }
    assert_eq!(shared.read_health().xrun_count, 4);
    assert!(!shared.read_health().overloaded);
    render_output_slice_with_elapsed(
        &mut engine,
        &mut watchdog,
        &shared,
        &mut buf,
        channels,
        sr,
        || budget.mul_f64(0.2),
    );
    assert!(!shared.read_health().overloaded);

    // Five consecutive overruns MUST trip the circuit breaker with click-free fade-out to exact 0.0.
    // Run the tripping and fast-path blocks under strict zero-heap-allocation checking.
    let mut max_fade_step = 0.0_f32;
    crate::mix_engine::tests::assert_no_heap_operations(|| {
        for _ in 0..5 {
            render_output_slice_with_elapsed(
                &mut engine,
                &mut watchdog,
                &shared,
                &mut buf,
                channels,
                sr,
                || budget.mul_f64(1.4),
            );
        }
        let fade_start = (frames - overload_fade_frames(sr)) * channels;
        for f in (fade_start..buf.len() - channels).step_by(channels) {
            let dl = (buf[f + channels] - buf[f]).abs();
            let dr = (buf[f + channels + 1] - buf[f + 1]).abs();
            max_fade_step = max_fade_step.max(dl).max(dr);
        }
        // Final frame of the tripping block must be exact silence (0.0, 0.0).
        assert_eq!(buf[buf.len() - 2], 0.0);
        assert_eq!(buf[buf.len() - 1], 0.0);

        // Next callback while latched must overwrite stale DMA contents with exact 0.0 (fast path).
        buf.fill(0.77);
        render_output_slice_with_elapsed(
            &mut engine,
            &mut watchdog,
            &shared,
            &mut buf,
            channels,
            sr,
            || Duration::from_micros(5),
        );
        assert!(buf.iter().all(|&s| s == 0.0));
    });

    assert!(
        max_fade_step < 0.25,
        "overload tail fade should stay smooth without a hard click, max_step={max_fade_step}"
    );
    let tripped = shared.read_health();
    assert_eq!(tripped.status, AudioStreamStatus::Overloaded);
    assert!(tripped.overloaded);
    assert!(!tripped.failed);
    assert_eq!(tripped.error_code, AudioErrorCode::OverloadCircuitBreaker);
    assert_eq!(tripped.xrun_count, 9);
    assert!(!shared.ctrl.playing.load(Ordering::Acquire));
    assert!(
        engine.voices().iter().all(|v| !v.active),
        "overload silence_in_place must clear all active voices"
    );

    // Recover via TransportIntent::Play { playing: true } -> clears latch and resumes audible audio!
    assert!(shared.push_transport(TransportIntent::Play { playing: true }));
    // First block right after resume (before next 16th-note step arrives) confirms reverb/delay tails were silenced.
    render_output_slice_with_elapsed(
        &mut engine,
        &mut watchdog,
        &shared,
        &mut buf,
        channels,
        sr,
        || budget.mul_f64(0.2),
    );
    let immediate_tail_peak = buf.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    assert!(
        immediate_tail_peak < 1e-4,
        "silence_in_place must clear ringing delay/reverb tails: {immediate_tail_peak}"
    );
    // Advance past one 16th-note step (6000 frames @ 120 BPM / 48 kHz) so the next step fires cleanly.
    let mut resumed_peak = 0.0_f32;
    for _ in 0..14 {
        render_output_slice_with_elapsed(
            &mut engine,
            &mut watchdog,
            &shared,
            &mut buf,
            channels,
            sr,
            || budget.mul_f64(0.2),
        );
        resumed_peak = resumed_peak.max(buf.iter().map(|s| s.abs()).fold(0.0_f32, f32::max));
    }
    let resumed = shared.read_health();
    assert_eq!(resumed.status, AudioStreamStatus::Running);
    assert!(!resumed.overloaded);
    assert_eq!(resumed.error_code, AudioErrorCode::None);
    assert!(shared.ctrl.playing.load(Ordering::Acquire));
    assert!(
        resumed_peak > 0.05,
        "resumed playback after overload must be audible: {resumed_peak}"
    );

    // Severe single-block stall (> 4x budget) while playing trips immediately on a single callback.
    render_output_slice_with_elapsed(
        &mut engine,
        &mut watchdog,
        &shared,
        &mut buf,
        channels,
        sr,
        || budget.mul_f64(4.5),
    );
    assert!(shared.read_health().overloaded);
    assert_eq!(buf[buf.len() - 2], 0.0);
    assert_eq!(buf[buf.len() - 1], 0.0);

    // Recover via TransportIntent::Reset { step: 0 } -> clears latch cleanly while staying paused.
    assert!(shared.push_transport(TransportIntent::Reset { step: 0 }));
    render_output_slice_with_elapsed(
        &mut engine,
        &mut watchdog,
        &shared,
        &mut buf,
        channels,
        sr,
        || budget.mul_f64(0.1),
    );
    let after_reset = shared.read_health();
    assert_eq!(after_reset.status, AudioStreamStatus::Running);
    assert!(!after_reset.overloaded);
    assert_eq!(after_reset.error_code, AudioErrorCode::None);
    assert!(!shared.ctrl.playing.load(Ordering::Acquire));

    // A single >4x stall while stopped and completely silent must NOT false-trip (sleep/wake safety).
    for _ in 0..2 {
        render_output_slice_with_elapsed(
            &mut engine,
            &mut watchdog,
            &shared,
            &mut buf,
            channels,
            sr,
            || budget.mul_f64(0.05),
        );
    }
    render_output_slice_with_elapsed(
        &mut engine,
        &mut watchdog,
        &shared,
        &mut buf,
        channels,
        sr,
        || budget.mul_f64(5.0),
    );
    assert!(
        !shared.read_health().overloaded,
        "single idle silent stall must not false-trip circuit breaker"
    );
}

#[test]
fn render_output_slice_handles_odd_block_sizes_mono_downmix_and_multichannel_zero_padding() {
    use crate::audio::runtime::{render_output_slice_with_elapsed, CallbackWatchdog};

    let sr = 48_000u32;
    let mut rack = RackPatch::default_synth();
    rack.pan = -0.5;
    let score = rack_project(16, all_notes(16, 1), rack).compile().unwrap();

    // 1. Variable & odd block sizes (32, 64, 137, 512, 2048) stay finite and track buffer_frames.
    let shared = Shared::new_arc();
    shared.ctrl.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score.clone(), Vec::new(), sr, Arc::clone(&shared));
    let mut watchdog = CallbackWatchdog::new();
    let mut total_energy = 0.0_f64;
    for &frames in &[32usize, 64, 137, 512, 2048, 137, 32] {
        let mut data = vec![0.99_f32; frames * 2];
        let budget = Duration::from_secs_f64(frames as f64 / f64::from(sr));
        render_output_slice_with_elapsed(
            &mut engine,
            &mut watchdog,
            &shared,
            &mut data,
            2,
            sr,
            || budget.mul_f64(0.15),
        );
        assert_eq!(shared.read_health().buffer_frames, frames as u32);
        for &s in &data {
            assert!(s.is_finite() && (-1.0..=1.0).contains(&s));
            total_energy += f64::from(s * s);
        }
    }
    assert!(
        total_energy > 1.0,
        "variable block sequence must produce audible energy"
    );

    // Tiny 32-frame block severe stall still fades smoothly to exact 0.0 at final frame.
    let mut tiny = vec![0.5_f32; 32 * 2];
    let tiny_budget = Duration::from_secs_f64(32.0 / f64::from(sr));
    render_output_slice_with_elapsed(
        &mut engine,
        &mut watchdog,
        &shared,
        &mut tiny,
        2,
        sr,
        || tiny_budget.mul_f64(5.0),
    );
    assert!(shared.read_health().overloaded);
    assert_eq!(tiny[tiny.len() - 2], 0.0);
    assert_eq!(tiny[tiny.len() - 1], 0.0);

    // 2. Mono downmix (1 ch) equals exact (L + R) * 0.5 of stereo render; 8 ch zero-pads channels 2..8.
    let make_pair = |score: ScoreWindow| {
        let sh = Shared::new_arc();
        sh.ctrl.playing.store(true, Ordering::Release);
        let eng = Engine::new(score, Vec::new(), sr, Arc::clone(&sh));
        (sh, eng, CallbackWatchdog::new())
    };
    let (sh_st, mut eng_st, mut wd_st) = make_pair(score.clone());
    let (sh_mo, mut eng_mo, mut wd_mo) = make_pair(score.clone());
    let (sh_8, mut eng_8, mut wd_8) = make_pair(score.clone());
    let (sh_pcm, mut eng_i16, mut wd_i16) = make_pair(score);
    let frames = 137usize;
    let mut stereo = vec![0.0_f32; frames * 2];
    let mut mono = vec![0.0_f32; frames];
    // Pre-fill 8-channel buffer (+ 3 partial trailing samples) with non-zero garbage.
    let mut multi = vec![0.88_f32; frames * 8 + 3];
    let mut pcm16 = vec![0_i16; frames * 2];
    let fast = || Duration::from_micros(50);

    render_output_slice_with_elapsed(&mut eng_st, &mut wd_st, &sh_st, &mut stereo, 2, sr, fast);
    render_output_slice_with_elapsed(&mut eng_mo, &mut wd_mo, &sh_mo, &mut mono, 1, sr, fast);
    render_output_slice_with_elapsed(&mut eng_8, &mut wd_8, &sh_8, &mut multi, 8, sr, fast);
    render_output_slice_with_elapsed(&mut eng_i16, &mut wd_i16, &sh_pcm, &mut pcm16, 2, sr, fast);
    let pcm16_peak = pcm16.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    assert!(
        pcm16_peak > 500,
        "i16 render must carry audible signal: {pcm16_peak}"
    );

    let mut max_stereo_diff = 0.0_f32;
    for f in 0..frames {
        let l = stereo[f * 2];
        let r = stereo[f * 2 + 1];
        max_stereo_diff = max_stereo_diff.max((l - r).abs());
        assert!(
            (mono[f] - (l + r) * 0.5).abs() < 1e-6,
            "mono frame {f} mismatch: {} vs {}",
            mono[f],
            (l + r) * 0.5
        );
        assert_eq!(multi[f * 8], l);
        assert_eq!(multi[f * 8 + 1], r);
        for ch in 2..8 {
            assert_eq!(
                multi[f * 8 + ch],
                0.0,
                "channel {ch} on frame {f} must be zero-padded"
            );
        }
    }
    // Partial trailing remainder beyond `frames * 8` must also be zeroed!
    assert!(multi[frames * 8..].iter().all(|&s| s == 0.0));
    assert!(
        max_stereo_diff > 0.01,
        "panned synth should have distinct L/R channels for mono downmix check"
    );
}

#[test]
fn engine_and_mixer_multi_sample_rate_stability_pdc_and_zero_rt_allocs() {
    use cadence_core::mixer::{CompressorPatch, DelayPatch, EffectKind, LimiterPatch, ReverbPatch};

    // Build a full mix with Synth + Sampler + Group + Return + Delay + Reverb + Compressor + Limiter (PDC!).
    let mut p = TestProject::empty();
    p.bpm = 128.0;
    p.bars = 2;
    p.end = EndRule::Loop;
    p.mixer.master.strip.gain = 1.0;

    let mut ch_synth = Channel::new(1, ChannelKind::Audio, "Synth");
    ch_synth.output = ChannelRef::Channel(3);
    ch_synth.inserts.push(EffectDevice {
        id: 10,
        name: "Comp".into(),
        bypassed: false,
        kind: EffectKind::Compressor(CompressorPatch {
            threshold_db: -18.0,
            ratio: 4.0,
            ..CompressorPatch::default()
        }),
    });
    ch_synth.sends.push(ChannelSend {
        target: 4,
        amount: 0.35,
        pre_fader: false,
    });
    let mut ch_smp = Channel::new(2, ChannelKind::Audio, "Sampler");
    ch_smp.output = ChannelRef::Channel(3);
    ch_smp.inserts.push(EffectDevice {
        id: 11,
        name: "ChannelLim".into(),
        bypassed: false,
        kind: EffectKind::Limiter(LimiterPatch {
            ceiling_db: -1.0,
            input_drive_db: 2.0,
            ..LimiterPatch::default()
        }),
    });
    let mut ch_grp = Channel::new(3, ChannelKind::Group, "Bus");
    ch_grp.inserts.push(EffectDevice {
        id: 12,
        name: "Delay".into(),
        bypassed: false,
        kind: EffectKind::Delay(DelayPatch {
            mix: 0.35,
            feedback: 0.55,
            ..DelayPatch::default()
        }),
    });
    let mut ch_ret = Channel::new(4, ChannelKind::Return, "Verb");
    ch_ret.inserts.push(EffectDevice {
        id: 13,
        name: "Reverb".into(),
        bypassed: false,
        kind: EffectKind::Reverb(ReverbPatch {
            mix: 1.0,
            decay_seconds: 1.8,
            ..ReverbPatch::default()
        }),
    });
    p.mixer.channels = vec![ch_synth, ch_smp, ch_grp, ch_ret];
    p.mixer.master.inserts.push(EffectDevice {
        id: 14,
        name: "MasterLim".into(),
        bypassed: false,
        kind: EffectKind::Limiter(LimiterPatch {
            ceiling_db: -0.5,
            input_drive_db: 3.0,
            ..LimiterPatch::default()
        }),
    });

    let pat_events = vec![note(0, 1), note(2, 5)];
    let mut smp_rack = RackPatch::default_sampler();
    {
        let smp = sampler_mut(&mut smp_rack);
        smp.path = Some("./test.wav".into());
        smp.one_shot = true;
    }
    p.instruments.push(TestInstrument {
        id: 1,
        name: "Lead".into(),
        rack: RackPatch::default_synth(),
        channel: 1,
    });
    p.instruments.push(TestInstrument {
        id: 2,
        name: "Hit".into(),
        rack: smp_rack,
        channel: 2,
    });
    p.lanes = vec![
        TestLane {
            id: 1,
            inst_id: 1,
            start_step: 0,
            length_steps: 32,
            pattern_steps: 4,
            events: pat_events.clone(),
        },
        TestLane {
            id: 2,
            inst_id: 2,
            start_step: 0,
            length_steps: 32,
            pattern_steps: 4,
            events: pat_events,
        },
    ];

    let score = p.compile().unwrap();
    let key = module_sample_key(2, 1, 1);

    for &sr in &[44_100u32, 48_000, 88_200, 96_000, 192_000] {
        let sample = synthetic_sample(4_800, 48_000, 330.0);
        let decoy = synthetic_sample(256, 48_000, 110.0);
        let bank = vec![(999_999, decoy), (key, sample)];
        let shared = Shared::new_arc();
        shared.ctrl.playing.store(true, Ordering::Release);
        let mut engine = Engine::new(score.clone(), bank, sr, Arc::clone(&shared));

        let mut peak = 0.0_f32;
        crate::mix_engine::tests::assert_no_heap_operations(|| {
            for _ in 0..4_096 {
                let frame = engine.next_frame();
                assert!(
                    frame[0].is_finite() && frame[1].is_finite(),
                    "non-finite frame at {sr} Hz: {frame:?}"
                );
                assert!(
                    frame[0].abs() < 4.0 && frame[1].abs() < 4.0,
                    "unstable amplitude at {sr} Hz: {frame:?}"
                );
                peak = peak.max(frame[0].abs()).max(frame[1].abs());
            }
        });
        assert!(peak > 0.05, "expected audible mix at {sr} Hz, got {peak}");
    }

    // Verify SamplerNode cached_bank_idx seamlessly recovers when a sorted SampleBank shifts slot indices mid-voice.
    let mut smp_zone = RackPatch::default_sampler().zones.remove(0);
    if let ModuleKind::Sampler(ref mut smp) = smp_zone.modules[0].kind {
        smp.path = Some("./test.wav".into());
        smp.one_shot = true;
    }
    let smp_graph = cadence_core::rack::compile_zone_graph(&smp_zone).unwrap();
    let sample = synthetic_sample(4_800, 48_000, 440.0);
    let decoy = synthetic_sample(256, 48_000, 110.0);
    let smp_key = module_sample_key(2, 1, 1);
    let bank_a = vec![(111, Arc::clone(&decoy)), (smp_key, Arc::clone(&sample))];
    let bank_b = vec![
        (smp_key, Arc::clone(&sample)),
        (u64::MAX, Arc::clone(&decoy)),
    ];
    let mut voice = crate::modular_voice::ModularVoice::new_boxed(
        &crate::modular_voice::ZoneTriggerSpec {
            inst_id: 2,
            zone: &smp_zone,
            graph: &smp_graph,
            sample_rate: 48_000.0,
            bpm: 120.0,
            zone_pan: 0.0,
            rack_tune: 0.0,
            is_preview: false,
        },
        crate::modular_voice::VoiceStart {
            midi: 60,
            velocity: 0.9,
            gate_frames: Some(4800),
            seed: 1,
            clock_seconds: 0.0,
            glide_from_pitch: None,
        },
    );
    let mut peak_before = 0.0_f32;
    for _ in 0..256 {
        let f = voice.next_frame(&bank_a, None);
        peak_before = peak_before.max(f[0].abs());
    }
    let mut peak_after = 0.0_f32;
    crate::mix_engine::tests::assert_no_heap_operations(|| {
        for _ in 0..256 {
            let f = voice.next_frame(&bank_b, None);
            assert!(f[0].is_finite() && f[1].is_finite());
            peak_after = peak_after.max(f[0].abs());
        }
    });
    assert!(peak_before > 0.05 && peak_after > 0.05);
}

#[test]
fn event_ring_and_scheduler_backpressure_and_live_note_off_release_all_fallback() {
    use crate::audio::scheduler::{StepScheduler, SUB_EVENT_QUEUE};
    use crate::audio::shared::MAILBOXES;
    use std::sync::atomic::AtomicU64;

    let mut fast_release_synth = RackPatch::default_synth();
    for m in &mut fast_release_synth.zones[0].modules {
        if let ModuleKind::Env(env) = &mut m.kind {
            env.attack_ms = 0.5;
            env.release_ms = 5.0;
        }
    }
    let score = rack_project(16, all_notes(16, 1), fast_release_synth)
        .compile()
        .unwrap();
    let inst_id = score.instruments[0].id;
    let shared = Shared::new_arc();
    shared.publish_input_tracks(&score);

    // 1. Live event mailbox overflow increments `event_overflows` cleanly without blocking.
    let packed_event = PackedRtEvent::LiveNoteOn {
        track_index: 0,
        midi: 60,
        velocity: 0.5,
        sustain: false,
    };
    for i in 0..MAILBOXES {
        assert!(
            shared.push_event_for_id(packed_event, inst_id),
            "slot {i} must accept before mailbox fills"
        );
    }
    assert!(!shared.push_event_for_id(packed_event, inst_id));
    assert_eq!(shared.out.event_overflows.load(Ordering::Relaxed), 1);

    // 2. When mailboxes are saturated, `live_note_off_instrument` triggers `release_all_requested`
    // fallback so a live Jam voice can NEVER stay permanently stuck.
    let rt = AudioRuntime::start_with_samples(score.clone(), Vec::new(), true).unwrap();
    assert!(rt.live_note_on_instrument(inst_id, 64, 0.85, true, None));
    wait_until(|| rt.snapshot().peak > 0.02);
    // Saturate live event mailboxes faster than one silent block (~5.3 ms) and send NoteOff.
    // Using held live notes ensures `release_all_requested` releases every saturated voice immediately.
    let mut overflowed = false;
    for _ in 0..(MAILBOXES * 3) {
        if !rt.live_note_on_instrument(inst_id, 60, 0.5, true, None) {
            overflowed = true;
            break;
        }
    }
    assert!(rt.live_note_off_instrument(inst_id, 64));
    assert!(
        overflowed || rt.snapshot().event_overflows > 0,
        "expected mailbox saturation under burst audition pressure"
    );
    wait_until(|| rt.snapshot().peak < 0.02);

    // 3. StepScheduler sub-event overflow (> 256 sub-step events on one step) increments overflows cleanly.
    let mut dense = score;
    let overflow_extra = 12usize;
    let total_events = SUB_EVENT_QUEUE + overflow_extra;
    dense.events = (0..total_events)
        .map(|i| ScoreEvent {
            inst_idx: 0,
            lane_id: Some(1),
            offset: 0.25 + (i as f32 * 0.001).min(0.6),
            midi: 60,
            velocity: 0.8,
            gate: 0.25,
            chord: Default::default(),
            chord_len: 0,
            lock_start: 0,
            lock_len: 0,
        })
        .collect();
    dense.step_ranges[0] = (0, total_events as u32);
    let mut scheduler = StepScheduler::new();
    let overflows = AtomicU64::new(0);
    scheduler.schedule_step(
        &dense,
        0,
        dense.step_seconds(),
        48_000.0,
        &overflows,
        |_, _, _, _| {},
    );
    assert_eq!(scheduler.pending_count(), SUB_EVENT_QUEUE);
    assert_eq!(overflows.load(Ordering::Relaxed), overflow_extra as u64);
}

#[test]
fn audio_tap_handle_overflow_tracks_dropped_frames_and_recovers() {
    let score = rack_project(16, all_notes(16, 1), RackPatch::default_synth())
        .compile()
        .unwrap();
    let shared = Shared::new_arc();
    shared.ctrl.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score, Vec::new(), 48_000, Arc::clone(&shared));
    let tap = AudioTapHandle::from_shared(Arc::clone(&shared));
    tap.start();

    let extra_dropped = 512usize;
    // Pre-advance the tap write cursor near capacity so we exercise real `next_frame`
    // publishing across the overflow boundary without synthesizing 262k redundant frames.
    let prefill = AUDIO_TAP_CAPACITY - 16;
    shared
        .spsc
        .tap
        .write
        .store(prefill as u64, Ordering::Release);
    for _ in 0..(16 + extra_dropped) {
        let _ = engine.next_frame();
    }

    let mut captured = Vec::new();
    let dropped = tap.drain(&mut captured);
    assert_eq!(dropped, extra_dropped as u64);
    assert_eq!(captured.len(), AUDIO_TAP_CAPACITY);
    assert!(captured
        .iter()
        .all(|f| f[0].is_finite() && f[1].is_finite()));

    // Subsequent frames drain cleanly with zero drops once consumer catches up.
    captured.clear();
    for _ in 0..64 {
        let _ = engine.next_frame();
    }
    let dropped_after = tap.drain(&mut captured);
    assert_eq!(dropped_after, 0);
    assert_eq!(captured.len(), 64);
    tap.stop();
}

#[test]
fn step_scheduler_idle_fast_path_and_exact_sub_step_firing_order() {
    use crate::audio::scheduler::StepScheduler;
    use std::sync::atomic::AtomicU64;

    let sr = 16_000.0; // 120 BPM -> 1 step = 0.125 s = 2000 frames exact.
    let mut p = rack_project(16, Vec::new(), RackPatch::default_synth());
    p.instruments.push(TestInstrument {
        id: 2,
        name: "Bass".into(),
        rack: RackPatch::default_synth(),
        channel: 1,
    });
    let mut score = p.compile().unwrap();
    let make_ev = |inst_idx: u8, offset: f32, midi: u8| ScoreEvent {
        inst_idx,
        lane_id: Some(1),
        offset,
        midi,
        velocity: 0.85,
        gate: 0.25,
        chord: Default::default(),
        chord_len: 0,
        lock_start: 0,
        lock_len: 0,
    };
    // Intentionally out of chronological order + tie at offset=0.25 across two instruments.
    score.events = vec![
        make_ev(0, 0.75, 72), // frame 1500
        make_ev(1, 0.25, 48), // frame 500, inst 1
        make_ev(0, 0.50, 67), // frame 1000
        make_ev(0, 0.25, 60), // frame 500, inst 0 (must fire before inst 1!)
    ];
    score.step_ranges[0] = (0, 4);

    let mut scheduler = StepScheduler::new();
    assert_eq!(scheduler.pending_count(), 0);
    assert_eq!(scheduler.earliest_fire_frame(), u64::MAX);

    let overflows = AtomicU64::new(0);
    let mut immediate_count = 0usize;
    scheduler.schedule_step(
        &score,
        0,
        score.step_seconds(),
        sr,
        &overflows,
        |_, _, _, _| {
            immediate_count += 1;
        },
    );
    assert_eq!(immediate_count, 0);
    assert_eq!(overflows.load(Ordering::Relaxed), 0);
    assert_eq!(scheduler.pending_count(), 4);
    assert_eq!(scheduler.earliest_fire_frame(), 500);

    let mut fired: Vec<(u64, u8, u8)> = Vec::new();
    for frame in 0..=1600u64 {
        scheduler.fire_due(|ev, _, _, _| {
            fired.push((frame, ev.inst_idx, ev.midi));
        });
        if frame < 500 {
            assert_eq!(scheduler.pending_count(), 4);
            assert_eq!(scheduler.earliest_fire_frame(), 500);
        } else if frame < 1000 {
            assert_eq!(scheduler.pending_count(), 2);
            assert_eq!(scheduler.earliest_fire_frame(), 1000);
        } else if frame < 1500 {
            assert_eq!(scheduler.pending_count(), 1);
            assert_eq!(scheduler.earliest_fire_frame(), 1500);
        } else {
            assert_eq!(scheduler.pending_count(), 0);
            assert_eq!(scheduler.earliest_fire_frame(), u64::MAX);
        }
        scheduler.advance_frame(score.step_seconds(), sr);
    }

    assert_eq!(
        fired,
        vec![(500, 0, 60), (500, 1, 48), (1000, 0, 67), (1500, 0, 72)]
    );

    // clear_pending / seek / reset restore exact O(1) idle invariants.
    scheduler.schedule_step(
        &score,
        0,
        score.step_seconds(),
        sr,
        &overflows,
        |_, _, _, _| {},
    );
    assert_eq!(scheduler.pending_count(), 4);
    scheduler.seek(4);
    assert_eq!(scheduler.pending_count(), 0);
    assert_eq!(scheduler.earliest_fire_frame(), u64::MAX);
}

#[test]
fn buffer_size_clamping_device_matching_inventory_panic_silence_and_change_summaries() {
    use crate::audio::runtime::{match_device_name_index, resolve_target_buffer_frames};
    use cadence_core::runtime::{
        default_auto_buffer_frames, AudioStreamRequest, AudioStreamStatus,
    };

    // 1. Buffer size resolution and hardware range clamping (including high-SR auto scaling).
    let auto_48 = default_auto_buffer_frames(48_000);
    assert_eq!(
        resolve_target_buffer_frames(None, Some((64, 2048)), 48_000),
        Some(auto_48)
    );
    assert_eq!(
        resolve_target_buffer_frames(None, Some((64, 8192)), 192_000),
        Some(default_auto_buffer_frames(192_000))
    );
    assert_eq!(
        resolve_target_buffer_frames(None, Some((64, 256)), 48_000),
        Some(256)
    );
    assert_eq!(
        resolve_target_buffer_frames(Some(64), Some((128, 1024)), 48_000),
        Some(128)
    );
    assert_eq!(
        resolve_target_buffer_frames(Some(4096), Some((128, 1024)), 48_000),
        Some(1024)
    );
    // Inverted hardware range bounds are handled safely without panic.
    assert_eq!(
        resolve_target_buffer_frames(Some(512), Some((1024, 128)), 48_000),
        Some(512)
    );
    assert_eq!(resolve_target_buffer_frames(Some(256), None, 48_000), None);

    // 2. Device matching prefers exact match over case-insensitive substring.
    let devices = ["Built-in Output", "Scarlett 2i2 USB", "Scarlett 2i2"];
    assert_eq!(match_device_name_index(&devices, "Scarlett 2i2"), Some(2));
    assert_eq!(match_device_name_index(&devices, "scarlett"), Some(1));
    assert_eq!(match_device_name_index(&devices, "   "), None);
    assert_eq!(match_device_name_index(&devices, "NonExistent"), None);

    // 3. AudioDeviceChange summary formatting covers all 5 variants.
    assert!(AudioDeviceChange::DefaultOutputChanged {
        from: "Speakers".into(),
        to: "Headphones".into(),
    }
    .summary()
    .contains("Headphones"));
    assert!(AudioDeviceChange::SampleRateChanged {
        device: "DAC".into(),
        from: 44_100,
        to: 48_000,
    }
    .summary()
    .contains("48000"));
    assert!(AudioDeviceChange::FormatChanged {
        device: "DAC".into(),
        from_channels: 2,
        to_channels: 8,
    }
    .summary()
    .contains("8 ch"));
    assert!(AudioDeviceChange::DeviceLost {
        device: "USB DAC".into(),
    }
    .summary()
    .contains("USB DAC"));
    assert!(AudioDeviceChange::StreamFailed {
        message: "halted".into(),
    }
    .summary()
    .contains("halted"));

    // 4. Silent runtime start_with_config, inventory, active_request, detect_device_change,
    // panic_silence, and non-destructive reconfigure_device error handling.
    let score = rack_project(16, all_notes(16, 1), RackPatch::default_synth())
        .compile()
        .unwrap();
    let inst_id = score.instruments[0].id;
    let req = AudioStreamRequest {
        output_device: None,
        sample_rate: Some(48_000),
        buffer_frames: Some(512),
    };
    let mut rt =
        AudioRuntime::start_with_config(score.clone(), Vec::new(), true, req.clone()).unwrap();
    assert_eq!(rt.active_request(), &req);
    assert_eq!(rt.snapshot().health.status, AudioStreamStatus::Silent);
    assert_eq!(rt.detect_device_change(), None);
    assert_eq!(rt.last_error(), None);

    let inv = rt.enumerate_inventory();
    assert!(inv.silent_mode);
    assert_eq!(inv.active_sample_rate, 48_000);
    assert_eq!(inv.active_format_label, "Silent");

    // panic_silence immediately kills held live note and pauses transport.
    assert!(rt.live_note_on_instrument(inst_id, 60, 0.9, true, None));
    assert!(rt.transport(TransportIntent::Play { playing: true }));
    wait_until(|| {
        let snap = rt.snapshot();
        snap.playing && snap.peak > 0.02
    });
    rt.panic_silence();
    wait_until(|| {
        let snap = rt.snapshot();
        !snap.playing && snap.peak < 1e-4
    });

    // Requesting an invalid stream configuration returns Err without killing the existing runtime
    // (validated pre-HAL so unit tests stay deterministic and never stall on OS audio drivers).
    let bad_req = AudioStreamRequest {
        output_device: None,
        sample_rate: Some(1),
        buffer_frames: None,
    };
    assert!(rt.reconfigure_device(score, Vec::new(), bad_req).is_err());
    assert!(!rt.is_failed());
    assert!(rt.tap_handle().is_alive());
}

#[test]
fn input_routing_metering_clip_clear_and_capture_ring_overflow() {
    use crate::audio::input::{process_input_slice, InputMeterState};
    use crate::audio::shared::{AUDIO_CAPTURE_CAPACITY, INPUT_DIGITAL_SILENCE_SEC};
    use cadence_core::runtime::{AudioInputMode, AudioInputStatus, CapturePhase};

    let shared = Shared::new_arc();
    let mut state = InputMeterState::new(48_000);

    // 1. Stereo routing + non-finite sanitization + peak/hold/clip metering.
    shared
        .ctrl
        .input_mode
        .store(AudioInputMode::Stereo.to_u8(), Ordering::Release);
    shared
        .ctrl
        .capture_phase
        .store(CapturePhase::Recording as u8, Ordering::Release);
    // Exact full-scale `1.0` must NOT clip; only `> 1.0` or non-finite samples latch `clipped`.
    let unit_in: Vec<f32> = vec![1.0, -1.0];
    process_input_slice(&mut state, &shared, &unit_in, 2, 48_000);
    assert!(
        !shared.read_input_telemetry().clipped,
        "exact 1.0 dBFS sample must not latch input clip"
    );
    shared.spsc.capture.reset_consumer();

    let stereo_in: Vec<f32> = vec![0.25, -0.5, f32::NAN, 0.75, 1.05, -0.1, f32::INFINITY, 0.4];
    process_input_slice(&mut state, &shared, &stereo_in, 2, 48_000);

    let tel = shared.read_input_telemetry();
    assert_eq!(tel.status, AudioInputStatus::Running);
    assert_eq!(tel.sample_rate, 48_000);
    assert_eq!(tel.channels, 2);
    assert_eq!(tel.buffer_frames, 4);
    assert!(
        tel.clipped,
        "> 1.0 or non-finite sample must latch input clip"
    );
    assert!(tel.peak_hold[0] >= 1.04);
    assert!(tel.peak_hold[1] >= 0.74);
    assert_eq!(tel.captured_frames, 4);

    // Verify captured stereo frames match sanitized input exactly.
    let mut drained = Vec::new();
    let (drained_count, dropped_count) = shared.spsc.capture.drain_into_vec(&mut drained, 16);
    assert_eq!(drained_count, 4);
    assert_eq!(dropped_count, 0);
    assert_eq!(
        drained,
        vec![[0.25, -0.5], [0.0, 0.75], [1.05, -0.1], [0.0, 0.4]]
    );

    // 2. MonoLeft and MonoRight duplicate the chosen channel onto both L and R.
    shared
        .ctrl
        .input_mode
        .store(AudioInputMode::MonoLeft.to_u8(), Ordering::Release);
    let interleaved = vec![0.3_f32, -0.8_f32, 0.6, -0.2];
    process_input_slice(&mut state, &shared, &interleaved, 2, 48_000);
    drained.clear();
    let (n_left, _) = shared.spsc.capture.drain_into_vec(&mut drained, 16);
    assert_eq!(n_left, 2);
    assert_eq!(drained[0], [0.3, 0.3]);

    shared
        .ctrl
        .input_mode
        .store(AudioInputMode::MonoRight.to_u8(), Ordering::Release);
    process_input_slice(&mut state, &shared, &interleaved, 2, 48_000);
    drained.clear();
    let (n_right, _) = shared.spsc.capture.drain_into_vec(&mut drained, 16);
    assert_eq!(n_right, 2);
    assert_eq!(drained[0], [-0.8, -0.8]);

    // 3. Clearing input clips resets clip latch and peak holds on next callback.
    shared.inp.input_clear_clips.store(true, Ordering::Release);
    shared.inp.input_clipped.store(false, Ordering::Relaxed);
    let quiet = vec![0.05_f32, 0.05_f32];
    process_input_slice(&mut state, &shared, &quiet, 2, 48_000);
    let cleared = shared.read_input_telemetry();
    assert!(!cleared.clipped);
    assert!(cleared.peak_hold[0] < 0.1);

    // 4. Overflowing the capture ring without draining increments dropped counter instead of panicking.
    let head = shared.spsc.capture.write.load(Ordering::Acquire);
    shared.spsc.capture.read.store(
        head.wrapping_sub(AUDIO_CAPTURE_CAPACITY as u64 - 2),
        Ordering::Release,
    );
    let burst = vec![0.1_f32; 16]; // 8 stereo frames -> 2 fit, 6 dropped
    process_input_slice(&mut state, &shared, &burst, 2, 48_000);
    assert_eq!(shared.spsc.capture.dropped.load(Ordering::Relaxed), 6);

    // 5. Sustained bit-for-bit 0.0 audio triggers `digital_silence` after 0.25 s across sample
    //    rates and callback sizes, and a single non-zero sample clears it immediately.
    for (sr, block_frames) in [
        (44_100u32, 256usize),
        (48_000, 64),
        (96_000, 256),
        (192_000, 512),
    ] {
        shared.reset_input_stream_state();
        state.clear();
        let threshold_frames = (f64::from(sr) * INPUT_DIGITAL_SILENCE_SEC).round() as usize;
        let zeros = vec![0.0_f32; block_frames * 2];
        let mut fed = 0usize;
        while fed + block_frames < threshold_frames {
            process_input_slice(&mut state, &shared, &zeros, 2, sr);
            fed += block_frames;
        }
        assert!(
            !shared.read_input_telemetry().digital_silence,
            "sr={sr} block={block_frames}: must not flag digital_silence before 0.25 s ({fed}/{threshold_frames} frames)"
        );
        // Feed the remaining frames to cross the 0.25 s boundary.
        let rem = threshold_frames.saturating_sub(fed);
        let rem_zeros = vec![0.0_f32; rem * 2];
        process_input_slice(&mut state, &shared, &rem_zeros, 2, sr);
        assert!(
            shared.read_input_telemetry().digital_silence,
            "sr={sr} block={block_frames}: must flag digital_silence once >= 0.25 s of zeros arrive"
        );
        shared
            .ctrl
            .input_mode
            .store(AudioInputMode::Stereo.to_u8(), Ordering::Release);
        let noise_floor = vec![1e-5_f32, 0.0];
        process_input_slice(&mut state, &shared, &noise_floor, 2, sr);
        assert!(
            !shared.read_input_telemetry().digital_silence,
            "sr={sr}: single non-zero sample must clear digital_silence immediately"
        );
    }

    // 6. Live input oscilloscope ring publishes signed-max mono trace lock-free while running
    //    and clears cleanly when the input stream resets.
    shared.reset_input_stream_state();
    assert!(shared
        .read_input_waveform(AudioInputStatus::Inactive)
        .is_empty());
    state.clear();
    let sine_stereo: Vec<f32> = (0..512)
        .flat_map(|i| {
            let v = (std::f32::consts::TAU * 440.0 * i as f32 / 48_000.0).sin() * 0.75;
            [v, v]
        })
        .collect();
    process_input_slice(&mut state, &shared, &sine_stereo, 2, 48_000);
    let wave = shared.read_input_waveform(AudioInputStatus::Running);
    assert_eq!(wave.len(), crate::audio::shared::WAVE_SAMPLES);
    assert!(
        wave.iter().any(|&s| s > 0.5) && wave.iter().any(|&s| s < -0.5),
        "input_waveform must reflect live signed hardware input amplitude"
    );
    shared.reset_input_stream_state();
    assert!(shared
        .read_input_waveform(AudioInputStatus::Inactive)
        .is_empty());
}

#[test]
fn input_monitor_drain_modes_resampling_drift_guard_and_ramp_out() {
    use crate::audio::input::{process_input_slice, InputMeterState, InputMonitorDrain};
    use cadence_core::runtime::{CapturePhase, InputMonitorMode};

    let shared = Shared::new_arc();
    let mut in_state = InputMeterState::new(44_100);
    let mut drain = InputMonitorDrain::new();

    // 1. InputMonitorMode::Off keeps monitoring silent.
    shared
        .ctrl
        .input_monitor_mode
        .store(InputMonitorMode::Off.to_u8(), Ordering::Release);
    let tone_44k: Vec<f32> = (0..1024)
        .flat_map(|i| {
            let s = (std::f64::consts::TAU * 440.0 * i as f64 / 44_100.0).sin() as f32 * 0.5;
            [s, -s]
        })
        .collect();
    process_input_slice(&mut in_state, &shared, &tone_44k, 2, 44_100);
    assert!(!shared.read_input_telemetry().monitoring);
    for _ in 0..128 {
        assert_eq!(drain.next_frame(&shared, 48_000.0), [0.0, 0.0]);
    }

    // 2. InputMonitorMode::Auto stays silent while Idle, activates when Armed/Recording.
    shared
        .ctrl
        .input_monitor_mode
        .store(InputMonitorMode::Auto.to_u8(), Ordering::Release);
    shared
        .ctrl
        .capture_phase
        .store(CapturePhase::Idle as u8, Ordering::Release);
    process_input_slice(&mut in_state, &shared, &tone_44k[..128], 2, 44_100);
    assert!(!shared.read_input_telemetry().monitoring);

    shared
        .ctrl
        .capture_phase
        .store(CapturePhase::Armed as u8, Ordering::Release);
    process_input_slice(&mut in_state, &shared, &tone_44k, 2, 44_100);
    assert!(shared.read_input_telemetry().monitoring);

    // Cross-rate linear resampling (44.1 kHz input -> 48 kHz output) produces finite non-zero stereo audio.
    let mut peak = 0.0_f32;
    for _ in 0..512 {
        let [l, r] = drain.next_frame(&shared, 48_000.0);
        assert!(l.is_finite() && r.is_finite());
        peak = peak.max(l.abs()).max(r.abs());
    }
    assert!(
        peak > 0.35,
        "resampled live monitor must carry audible input signal: peak={peak}"
    );

    // 3. Clock-drift guard trims excess buffered monitor frames when depth exceeds high-water mark,
    //    preserving at least one input callback buffer (`target_depth`) to prevent immediate underrun.
    shared
        .ctrl
        .input_monitor_mode
        .store(InputMonitorMode::On.to_u8(), Ordering::Release);
    for _ in 0..4 {
        process_input_slice(&mut in_state, &shared, &tone_44k, 2, 44_100);
    }
    let (high_water, target_depth) = crate::audio::input::monitor_watermarks(44_100.0, 1024);
    let queued_before = shared.spsc.monitor.queued_frames();
    assert!(queued_before > high_water);
    let _ = drain.next_frame(&shared, 48_000.0);
    let queued_after = shared.spsc.monitor.queued_frames();
    assert!(
        queued_after <= target_depth && queued_after + 4 >= target_depth,
        "drift guard must trim excess monitor latency back to target depth ({target_depth}): got {queued_after}"
    );

    // 4. Switching monitoring Off ramps smoothly down to zero (no instant click).
    shared
        .ctrl
        .input_monitor_mode
        .store(InputMonitorMode::Off.to_u8(), Ordering::Release);
    shared.refresh_monitoring_active();
    let mut prev = drain.next_frame(&shared, 48_000.0);
    let mut max_step = 0.0_f32;
    for _ in 0..128 {
        let cur = drain.next_frame(&shared, 48_000.0);
        max_step = max_step
            .max((cur[0] - prev[0]).abs())
            .max((cur[1] - prev[1]).abs());
        prev = cur;
    }
    assert_eq!(
        prev,
        [0.0, 0.0],
        "monitor must reach exact silence after ramp-out"
    );
    assert!(
        max_step < 0.25,
        "monitor ramp-out should be smooth: max_step={max_step}"
    );
}

#[test]
fn input_monitor_drain_scales_watermarks_and_ramp_for_high_sr_and_large_buffers() {
    use crate::audio::input::{
        monitor_watermarks, process_input_slice, InputMeterState, InputMonitorDrain,
    };
    use cadence_core::runtime::InputMonitorMode;

    // At 192 kHz with 1024-frame callbacks (5.33 ms/callback), two stacked callbacks (2048 frames)
    // must NOT trip the drift guard, and draining 1024 frames after a drift trim must not underrun.
    for (sr, buf_frames) in [
        (44_100u32, 256usize),
        (48_000, 256),
        (96_000, 512),
        (192_000, 1024),
        (192_000, 2048),
    ] {
        let shared = Shared::new_arc();
        shared
            .ctrl
            .input_monitor_mode
            .store(InputMonitorMode::On.to_u8(), Ordering::Release);
        let mut in_state = InputMeterState::new(sr);
        let mut drain = InputMonitorDrain::new();
        let (high_water, target_depth) = monitor_watermarks(f64::from(sr), buf_frames as u64);
        assert!(
            high_water >= (buf_frames as u64) * 3,
            "sr={sr} buf={buf_frames}: high_water={high_water} must exceed 3x callback size"
        );
        assert!(
            target_depth >= buf_frames as u64,
            "sr={sr} buf={buf_frames}: target_depth={target_depth} must cover at least one callback"
        );

        let chunk: Vec<f32> = (0..buf_frames)
            .flat_map(|i| {
                let s =
                    (std::f64::consts::TAU * 440.0 * i as f64 / f64::from(sr)).sin() as f32 * 0.5;
                [s, -s]
            })
            .collect();

        // Push 2 callbacks of jitter (2 * buf_frames <= high_water): must NOT trim or drop frames.
        process_input_slice(&mut in_state, &shared, &chunk, 2, sr);
        process_input_slice(&mut in_state, &shared, &chunk, 2, sr);
        let write_before = shared.spsc.monitor.write.load(Ordering::Acquire);
        let _ = drain.next_frame(&shared, f64::from(sr));
        let queued = write_before.wrapping_sub(shared.spsc.monitor.read.load(Ordering::Relaxed));
        assert!(
            queued >= (buf_frames * 2 - 4) as u64,
            "sr={sr} buf={buf_frames}: normal 2-buffer jitter falsely triggered drift trim (queued={queued})"
        );

        // Overflow past high_water -> drift guard trims cleanly to target_depth and sustains one full callback.
        while shared.spsc.monitor.queued_frames() <= high_water {
            process_input_slice(&mut in_state, &shared, &chunk, 2, sr);
        }
        let mut min_abs_tail = 0.0_f32;
        for i in 0..buf_frames {
            let y = drain.next_frame(&shared, f64::from(sr));
            assert!(y[0].is_finite() && y[1].is_finite());
            if i + 32 >= buf_frames {
                min_abs_tail = min_abs_tail.max(y[0].abs()).max(y[1].abs());
            }
        }
        assert!(
            min_abs_tail > 0.05,
            "sr={sr} buf={buf_frames}: monitor underran within one callback after drift trim"
        );
    }

    // Asymmetric output buffer & 4:1 downsampling (e.g. 48k/256 mic -> 48k/2048 DAC, or
    // 192k/512 input -> 48k/512 output) must size high_water/target_depth for `out_buf * step`.
    for (in_sr, in_buf, out_sr, out_buf) in [
        (48_000u32, 256usize, 48_000.0_f64, 2048usize),
        (192_000u32, 512usize, 48_000.0_f64, 512usize),
    ] {
        let shared = Shared::new_arc();
        shared
            .out
            .buffer_frames
            .store(out_buf as u32, Ordering::Release);
        shared
            .ctrl
            .input_monitor_mode
            .store(InputMonitorMode::On.to_u8(), Ordering::Release);
        let mut in_state = InputMeterState::new(in_sr);
        let mut drain = InputMonitorDrain::new();
        let step = (f64::from(in_sr) / out_sr).clamp(0.25, 4.0);
        let out_buf_in = (out_buf as f64 * step).ceil() as u64;
        let (high_water, target_depth) =
            monitor_watermarks(f64::from(in_sr), (in_buf as u64).max(out_buf_in));
        assert!(target_depth >= out_buf_in);

        let chunk: Vec<f32> = (0..in_buf)
            .flat_map(|i| {
                let s = (std::f64::consts::TAU * 440.0 * i as f64 / f64::from(in_sr)).sin() as f32
                    * 0.5;
                [s, -s]
            })
            .collect();
        while shared.spsc.monitor.queued_frames() <= high_water {
            process_input_slice(&mut in_state, &shared, &chunk, 2, in_sr);
        }
        // Draining one full synchronous output callback after drift trim must not starve.
        let mut tail_peak = 0.0_f32;
        for i in 0..out_buf {
            let y = drain.next_frame(&shared, out_sr);
            assert!(y[0].is_finite() && y[1].is_finite());
            if i + 32 >= out_buf {
                tail_peak = tail_peak.max(y[0].abs()).max(y[1].abs());
            }
        }
        assert!(
            tail_peak > 0.05,
            "in={in_sr}/{in_buf} out={out_sr}/{out_buf}: starved mid-callback after drift trim"
        );
    }
}

#[test]
fn quantized_capture_gate_and_24bit_wav_latency_finalization() {
    use crate::audio::input::{process_input_slice, InputMeterState};
    use cadence_core::runtime::{AudioInputStatus, CaptureArmSpec, CapturePhase};

    // 120 BPM @ 16 kHz -> 16th step = 2000 frames exact.
    let sr = 16_000_u32;
    let frames_per_step = 2000_usize;
    let score = rack_project(16, Vec::new(), RackPatch::default_synth())
        .compile()
        .unwrap();
    let shared = Shared::new_arc();
    shared.ctrl.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));
    let mut in_state = InputMeterState::new(sr);

    // Configure quantized punch-in at step 4, punch-out at step 8, 64 tail frames.
    let spec = CaptureArmSpec {
        quantized: true,
        punch_in_step: 4,
        punch_out_step: Some(8),
        tail_frames: 64,
    };
    shared
        .ctrl
        .capture_quantized
        .store(spec.quantized, Ordering::Relaxed);
    shared
        .ctrl
        .capture_punch_in_step
        .store(spec.punch_in_step, Ordering::Release);
    shared
        .ctrl
        .capture_has_punch_out
        .store(spec.punch_out_step.is_some(), Ordering::Release);
    shared
        .ctrl
        .capture_punch_out_step
        .store(spec.punch_out_step.unwrap_or(0), Ordering::Release);
    shared
        .ctrl
        .capture_tail_frames
        .store(spec.tail_frames, Ordering::Release);
    shared
        .ctrl
        .capture_phase
        .store(CapturePhase::Armed as u8, Ordering::Release);

    // Prime input stream status as Running with pre-punch audio (must NOT be captured).
    let pre_audio = vec![0.9_f32; 256 * 2];
    process_input_slice(&mut in_state, &shared, &pre_audio, 2, sr);
    assert_eq!(
        shared.read_input_telemetry().status,
        AudioInputStatus::Running
    );
    assert_eq!(shared.read_input_telemetry().captured_frames, 0);

    // Advance steps 0..4 (must stay Armed and capture zero frames).
    for _ in 0..(4 * frames_per_step - 10) {
        let _ = engine.next_frame();
    }
    assert_eq!(
        shared.read_input_telemetry().capture_phase,
        CapturePhase::Armed
    );
    process_input_slice(&mut in_state, &shared, &pre_audio, 2, sr);
    assert_eq!(shared.read_input_telemetry().captured_frames, 0);

    // Cross into step 4 -> engine transitions Armed -> Recording!
    for _ in 0..20 {
        let _ = engine.next_frame();
    }
    assert_eq!(
        shared.read_input_telemetry().capture_phase,
        CapturePhase::Recording
    );

    // Feed 400 stereo frames during steps 4..8.
    let active_in: Vec<f32> = (0..400)
        .flat_map(|i| {
            let s = (std::f64::consts::TAU * 440.0 * i as f64 / f64::from(sr)).sin() as f32 * 0.6;
            [s, s * 0.5]
        })
        .collect();
    process_input_slice(&mut in_state, &shared, &active_in, 2, sr);
    assert_eq!(shared.read_input_telemetry().captured_frames, 400);

    // Advance across step 8 -> engine transitions Recording -> Finishing!
    for _ in 0..(4 * frames_per_step + 20) {
        let _ = engine.next_frame();
    }
    assert_eq!(
        shared.read_input_telemetry().capture_phase,
        CapturePhase::Finishing
    );

    // Feed 100 more stereo frames: only 64 tail frames are captured, then Finishing -> Idle!
    let tail_in = vec![0.25_f32; 100 * 2];
    process_input_slice(&mut in_state, &shared, &tail_in, 2, sr);
    let done_tel = shared.read_input_telemetry();
    assert_eq!(done_tel.capture_phase, CapturePhase::Idle);
    assert_eq!(done_tel.captured_frames, 464);

    // Test finalize_recording_wav: positive trim, negative pad, edge ramps, atomic 24-bit WAV + Symphonia decode.
    let dir = tempfile::tempdir().unwrap();
    let raw: Vec<[f32; 2]> = (0..4800)
        .map(|i| {
            let s = (std::f64::consts::TAU * 440.0 * i as f64 / 48_000.0).sin() as f32 * 0.5;
            [s, -s * 0.75]
        })
        .collect();

    // Positive latency trim (200 frames trimmed from head).
    let trimmed_wav = dir.path().join("take_trimmed.wav");
    let stats_trim = finalize_recording_wav(&raw, 48_000, 200, &trimmed_wav).unwrap();
    assert_eq!(stats_trim.frames, 4600);
    assert_eq!(stats_trim.sample_rate, 48_000);
    assert!(
        stats_trim.peak_left_db > -7.0 && stats_trim.peak_left_db < -5.5,
        "expected ~-6.0 dBFS peak on 0.5 sine: got {} dB",
        stats_trim.peak_left_db
    );
    assert_eq!(stats_trim.full_scale_samples, 0);

    let reader = hound::WavReader::open(&trimmed_wav).unwrap();
    assert_eq!(reader.spec().channels, 2);
    assert_eq!(reader.spec().sample_rate, 48_000);
    assert_eq!(reader.spec().bits_per_sample, 24);
    assert_eq!(reader.spec().sample_format, hound::SampleFormat::Int);

    // Verify cadence-core's Symphonia loader decodes the 24-bit WAV cleanly with fade-in/out edge ramps!
    let loaded =
        cadence_core::sampler::load_sample_file(&trimmed_wav, Some("./take_trimmed.wav".into()))
            .unwrap();
    assert_eq!(loaded.frames, 4600);
    assert_eq!(loaded.channels, 2);
    assert_eq!(loaded.sample_rate, 48_000);
    assert!(
        loaded.left[0].abs() < 1e-4,
        "first frame must be ramped from 0 to avoid clicks: {}",
        loaded.left[0]
    );
    assert!(
        loaded.left[loaded.frames - 1].abs() < 1e-4,
        "final frame must be ramped to 0 to avoid clicks: {}",
        loaded.left[loaded.frames - 1]
    );

    // Negative latency trim (-128 frames prepends 128 silent frames).
    let padded_wav = dir.path().join("take_padded.wav");
    let stats_pad = finalize_recording_wav(&raw, 48_000, -128, &padded_wav).unwrap();
    assert_eq!(stats_pad.frames, 4928);
    let loaded_pad =
        cadence_core::sampler::load_sample_file(&padded_wav, Some("./take_padded.wav".into()))
            .unwrap();
    assert_eq!(loaded_pad.frames, 4928);
    assert!(loaded_pad.left[..128].iter().all(|&s| s.abs() < 1e-5));
}

#[test]
fn rack_bus_wide_open_cutoff_bypasses_svf_at_all_sample_rates() {
    use cadence_core::rack::{
        InPort, ModuleKind, OutModule, PatchCable, PitchTracking, RackModule, RackPatch, RackZone,
        VcoModule, VoiceSettings, Waveform,
    };

    // High-frequency sine routed directly VCO -> Out with RackPatch.cutoff_hz = 20_000 Hz, res = 0.0.
    // Must bypass the Rack-bus SVF cleanly even when sr * 0.45 < 19_900 Hz (24 kHz and 44.1 kHz).
    for (sr, sine_hz) in [
        (24_000u32, 8_500.0_f32),
        (44_100, 16_000.0),
        (48_000, 16_000.0),
        (96_000, 16_000.0),
    ] {
        let make_rack = |rack_cutoff: f32| RackPatch {
            zones: vec![RackZone {
                id: 1,
                name: "Sine".into(),
                low_midi: 0,
                high_midi: 127,
                root_midi: 60,
                low_vel: 0.0,
                high_vel: 1.0,
                gain_db: 0.0,
                pan: 0.0,
                choke_group: None,
                choke_scope_id: None,
                voice: VoiceSettings::default(),
                modules: vec![
                    RackModule::new(
                        1,
                        "Osc",
                        ModuleKind::Vco(VcoModule {
                            waveform: Waveform::Sine,
                            pitch_tracking: PitchTracking::Fixed,
                            fixed_hz: sine_hz,
                            level: 0.5,
                            ..VcoModule::default()
                        }),
                    ),
                    RackModule::new(2, "Out", ModuleKind::Out(OutModule::default())),
                ],
                cables: vec![PatchCable::new(1, 1, 2, InPort::In, 1.0)],
            }],
            gain_db: 0.0,
            pan: 0.0,
            tune_semitones: 0.0,
            cutoff_hz: rack_cutoff,
            resonance: 0.0,
            kit_name: String::new(),
        };

        let render_rms = |rack_cutoff: f32| -> (f64, bool) {
            let held = NoteEvent::degree(0, 1).with_velocity(1.0).with_gate(1.0);
            let mut p = rack_project(1, vec![held], make_rack(rack_cutoff));
            p.bars = 1;
            p.lanes[0].length_steps = 16;
            let score = p.compile().unwrap();
            let shared = Shared::new_arc();
            shared.ctrl.playing.store(true, Ordering::Release);
            let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));
            let warmup = (sr as usize) / 50; // 20 ms (well inside 125 ms step gate)
            let measure = (sr as usize) / 20; // 50 ms
            let mut sum_sq = 0.0_f64;
            let mut svf_active = false;
            for i in 0..(warmup + measure) {
                let frame = engine.next_frame();
                if i == warmup {
                    svf_active = engine
                        .voices()
                        .iter()
                        .any(|v| v.active && v.rack_svf_was_active);
                }
                if i >= warmup {
                    sum_sq += f64::from(frame[0]) * f64::from(frame[0]);
                }
            }
            ((sum_sq / measure as f64).sqrt(), svf_active)
        };

        let (rms_open, svf_open) = render_rms(20_000.0);
        let (rms_closed, svf_closed) = render_rms(2_000.0);
        assert!(
            !svf_open,
            "sr={sr}: wide-open rack cutoff (20 kHz, res 0) must bypass Rack-bus SVF"
        );
        assert!(
            svf_closed,
            "sr={sr}: closed rack cutoff (2 kHz) must engage Rack-bus SVF"
        );
        // Expected RMS of 0.5-amplitude mono sine centered by equal-power pan (1/sqrt(2)): 0.5 * 0.5 = 0.25.
        let diff_db = (20.0 * (rms_open / 0.25).log10()).abs();
        assert!(
            diff_db < 0.2,
            "sr={sr}: wide-open sine must stay at unity (got rms={rms_open:.4}, diff={diff_db:.2} dB)"
        );
        assert!(
            rms_closed < rms_open * 0.2,
            "sr={sr}: 2 kHz rack LPF must attenuate {sine_hz} Hz sine strongly (open={rms_open:.4}, closed={rms_closed:.4})"
        );
    }
}

#[test]
fn mono_portamento_glides_across_detached_rests_after_voice_retirement_and_clears_on_reset() {
    let sr = 16_000_u32;
    let mut rack = RackPatch::default_synth();
    rack.zones[0].voice.voice_mode = VoiceMode::Mono;
    rack.zones[0].voice.legato = true;
    rack.zones[0].voice.glide_ms = 60.0;
    let env = amp_env_mut(&mut rack);
    env.attack_ms = 1.0;
    env.decay_ms = 10.0;
    env.sustain = 0.8;
    env.release_ms = 15.0;

    let n1 = note(0, 1).with_gate(0.25);
    let n2 = note(8, 8).with_gate(0.75); // +1 octave above degree 1
    let score = rack_project(16, vec![n1, n2], rack).compile().unwrap();
    let shared = Shared::new_arc();
    shared.ctrl.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));

    // Frame 0 triggers step 0 (very first note after init): must start cleanly at target pitch.
    let _ = engine.next_frame();
    let first_voice = engine
        .voices()
        .iter()
        .find(|v| v.active)
        .expect("step 0 note must be active");
    let pitch1 = first_voice.modular.target_note_pitch();
    assert_eq!(
        first_voice.modular.current_note_pitch(),
        pitch1,
        "first mono note after reset must not phantom-glide"
    );

    // Advance 6 steps (750 ms @ 120 BPM): short gate + 15 ms release must retire completely.
    for _ in 1..12_000 {
        let _ = engine.next_frame();
    }
    assert!(
        engine.voices().iter().all(|v| !v.active),
        "mono voice must retire cleanly before the detached second note"
    );

    // Advance across step 8 (frame 16_000) under zero-alloc guard: detached note 2 must glide from pitch1.
    crate::mix_engine::tests::assert_no_heap_operations(|| {
        for _ in 12_000..16_016 {
            let _ = engine.next_frame();
        }
    });
    let second_voice = engine
        .voices()
        .iter()
        .find(|v| v.active)
        .expect("step 8 detached note must be active");
    let pitch2 = second_voice.modular.target_note_pitch();
    let curr2 = second_voice.modular.current_note_pitch();
    assert!(
        (pitch2 - (pitch1 + 12.0)).abs() < 1e-6,
        "step 8 should target one octave above step 0 (p1={pitch1}, p2={pitch2})"
    );
    assert!(
        curr2 > pitch1 && curr2 < pitch2 - 6.0,
        "detached mono note after voice retirement must glide smoothly from prior pitch (p1={pitch1}, curr={curr2}, p2={pitch2})"
    );

    // After silencing and seeking transport back to step 0 (which clears voice pool),
    // note 1 starts cleanly at pitch1 again with no stale glide memory.
    engine.silence_in_place();
    engine.seek_to_step(0);
    let _ = engine.next_frame();
    let reset_voice = engine
        .voices()
        .iter()
        .find(|v| v.active)
        .expect("step 0 after seek must be active");
    assert_eq!(
        reset_voice.modular.current_note_pitch(),
        pitch1,
        "transport seek/clear_all must clear mono portamento pitch memory"
    );
}

#[test]
fn watchdog_ema_time_based_overload_sr_scaled_fade_and_engine_pdc_telemetry() {
    use crate::audio::runtime::{
        overload_fade_frames, render_output_slice_with_elapsed, CallbackWatchdog,
        OVERLOAD_FADE_BUF_CAPACITY,
    };
    use cadence_core::dsp::limiter_lookahead_frames;
    use cadence_core::mixer::{EffectKind, LimiterPatch};
    use cadence_core::runtime::AudioInputTelemetry;

    // 1. Overload fade frame count scales proportionally with sample rate and stays within buffer capacity.
    assert_eq!(overload_fade_frames(48_000), 128);
    assert_eq!(overload_fade_frames(96_000), 256);
    assert!((overload_fade_frames(192_000) as isize - 512).abs() <= 2);
    assert_eq!(overload_fade_frames(384_000), OVERLOAD_FADE_BUF_CAPACITY);

    // 2. CallbackWatchdog EMA step response stays sample-rate- and buffer-size-invariant
    //    between 48 kHz / 512 frames and 192 kHz / 64 frames (120 ms tau -> ~63.2% at 120 ms).
    let measure_step_ema = |sr: u32, frames: usize| -> f32 {
        let score = rack_project(16, Vec::new(), RackPatch::default_synth())
            .compile()
            .unwrap();
        let shared = Shared::new_arc();
        let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));
        let mut watchdog = CallbackWatchdog::new();
        let mut buf = vec![0.0_f32; frames * 2];
        let budget = Duration::from_secs_f64(frames as f64 / f64::from(sr));

        // Seed EMA at 0.0 on first callback.
        render_output_slice_with_elapsed(
            &mut engine,
            &mut watchdog,
            &shared,
            &mut buf,
            2,
            sr,
            || Duration::ZERO,
        );
        // Run 120 ms of callbacks at 80% budget load -> EMA should reach 0.8 * (1 - 1/e) ~= 0.5057.
        let blocks = (0.120 / budget.as_secs_f64()).round() as usize;
        for _ in 0..blocks {
            render_output_slice_with_elapsed(
                &mut engine,
                &mut watchdog,
                &shared,
                &mut buf,
                2,
                sr,
                || budget.mul_f64(0.8),
            );
        }
        shared.read_health().cpu_load
    };

    let ema_48k = measure_step_ema(48_000, 512);
    let ema_192k_64 = measure_step_ema(192_000, 64);
    let expected_ema = 0.8 * (1.0 - (-1.0_f32).exp());
    assert!(
        (ema_48k - expected_ema).abs() < 0.03,
        "48k/512 EMA={ema_48k}, expected ~{expected_ema}"
    );
    assert!(
        (ema_192k_64 - expected_ema).abs() < 0.03,
        "192k/64 EMA={ema_192k_64}, expected ~{expected_ema}"
    );
    assert!(
        (ema_48k - ema_192k_64).abs() < 0.03,
        "EMA drifted across sample rate / buffer size: 48k={ema_48k} vs 192k/64={ema_192k_64}"
    );

    // 3. Time-based sustained overload at 192 kHz / 64 frames (0.333 ms/callback):
    //    10 consecutive overruns (3.33 ms) must NOT false-trip, while >= 50 ms sustained MUST trip.
    //    Also verify 192 kHz overload fade-out ramps smoothly over ~512 frames with zero heap ops.
    let mut rack = RackPatch::default_synth();
    amp_env_mut(&mut rack).sustain = 1.0;
    let score_192 = rack_project(16, all_notes(16, 1), rack).compile().unwrap();
    let shared_192 = Shared::new_arc();
    shared_192.ctrl.playing.store(true, Ordering::Release);
    let mut eng_192 = Engine::new(
        score_192.clone(),
        Vec::new(),
        192_000,
        Arc::clone(&shared_192),
    );
    let mut wd_192 = CallbackWatchdog::new();
    let mut buf_64 = vec![0.0_f32; 64 * 2];
    let budget_64 = Duration::from_secs_f64(64.0 / 192_000.0);
    for _ in 0..10 {
        render_output_slice_with_elapsed(
            &mut eng_192,
            &mut wd_192,
            &shared_192,
            &mut buf_64,
            2,
            192_000,
            || budget_64.mul_f64(1.3),
        );
    }
    assert!(
        !shared_192.read_health().overloaded,
        "10 brief overruns (3.3 ms) at 192 kHz / 64 fr must not false-trip"
    );
    for _ in 0..145 {
        render_output_slice_with_elapsed(
            &mut eng_192,
            &mut wd_192,
            &shared_192,
            &mut buf_64,
            2,
            192_000,
            || budget_64.mul_f64(1.3),
        );
    }
    assert!(
        shared_192.read_health().overloaded,
        "sustained >= 50 ms of overruns at 192 kHz / 64 fr must trip overload circuit breaker"
    );

    // Verify 192 kHz large-block overload fade uses SR-scaled ~512-frame Hann ramp with zero heap ops.
    let shared_fade = Shared::new_arc();
    shared_fade.ctrl.playing.store(true, Ordering::Release);
    let mut eng_fade = Engine::new(score_192, Vec::new(), 192_000, Arc::clone(&shared_fade));
    let mut wd_fade = CallbackWatchdog::new();
    let fade_frames = overload_fade_frames(192_000);
    let block_192 = 1024usize;
    let mut buf_192 = vec![0.0_f32; block_192 * 2];
    let budget_192 = Duration::from_secs_f64(block_192 as f64 / 192_000.0);
    for _ in 0..4 {
        render_output_slice_with_elapsed(
            &mut eng_fade,
            &mut wd_fade,
            &shared_fade,
            &mut buf_192,
            2,
            192_000,
            || budget_192.mul_f64(0.2),
        );
    }
    let mut max_step_192 = 0.0_f32;
    crate::mix_engine::tests::assert_no_heap_operations(|| {
        render_output_slice_with_elapsed(
            &mut eng_fade,
            &mut wd_fade,
            &shared_fade,
            &mut buf_192,
            2,
            192_000,
            || budget_192.mul_f64(4.5),
        );
        let fade_start = (block_192 - fade_frames) * 2;
        for f in (fade_start..buf_192.len() - 2).step_by(2) {
            max_step_192 = max_step_192
                .max((buf_192[f + 2] - buf_192[f]).abs())
                .max((buf_192[f + 3] - buf_192[f + 1]).abs());
        }
        assert_eq!(buf_192[buf_192.len() - 2], 0.0);
        assert_eq!(buf_192[buf_192.len() - 1], 0.0);
    });
    assert!(shared_fade.read_health().overloaded);
    assert!(
        max_step_192 < 0.15,
        "192 kHz overload fade-out must be smooth over {fade_frames} frames: max_step={max_step_192}"
    );

    // 4. Engine publishes MixerEngine::total_output_latency_frames() to AudioHealth::pdc_latency_frames
    //    on Engine::new and on every live adopt(), feeding round_trip_latency_ms across sample rates.
    for sr in [44_100u32, 48_000, 96_000, 192_000] {
        let lookahead = limiter_lookahead_frames(f64::from(sr)) as u32;
        let mut p = rack_project(16, Vec::new(), RackPatch::default_synth());
        let dry_score = p.compile().unwrap();
        let sh = Shared::new_arc();
        sh.out.buffer_frames.store(512, Ordering::Release);
        let mut eng = Engine::new(dry_score, Vec::new(), sr, Arc::clone(&sh));
        assert_eq!(sh.read_health().pdc_latency_frames, 0, "sr={sr}");

        // Live-adopt a Master Limiter -> pdc_latency_frames updates to `lookahead`.
        p.mixer.master.inserts.push(EffectDevice {
            id: 901,
            name: "Master Limiter".into(),
            bypassed: false,
            kind: EffectKind::Limiter(LimiterPatch::default()),
        });
        eng.publish_score_update(p.compile().unwrap());
        eng.poll_controls();
        let health = sh.read_health();
        assert_eq!(
            health.pdc_latency_frames, lookahead,
            "sr={sr}: Engine adopt must publish Master Limiter PDC latency"
        );

        let inp = AudioInputTelemetry {
            sample_rate: sr,
            buffer_frames: 256,
            ..AudioInputTelemetry::default()
        };
        let rt_ms = inp.round_trip_latency_ms(health, sr, 0.0).unwrap();
        let expected_ms = (256 + 512 + lookahead) as f32 * 1000.0 / sr as f32;
        assert!(
            (rt_ms - expected_ms).abs() < 1e-3,
            "sr={sr}: round_trip_latency_ms={rt_ms} expected={expected_ms}"
        );
    }

    // 5. Verify sample-rate-invariant meter publication cadence & Rack-bus SVF control stride masks.
    for (sr, expected_meter_stride, expected_svf_mask) in [
        (44_100u32, 256usize, 7u32),
        (48_000, 256, 7),
        (96_000, 512, 15),
        (192_000, 1024, 31),
    ] {
        let score = rack_project(16, Vec::new(), RackPatch::default_synth())
            .compile()
            .unwrap();
        let sh = Shared::new_arc();
        let mut eng = Engine::new(score, Vec::new(), sr, Arc::clone(&sh));
        assert_eq!(
            eng.voices()[0].rack_svf_mask,
            expected_svf_mask,
            "sr={sr}: rack_svf_mask mismatch"
        );
        let gen_start = sh.out.mixer_meter_generation.load(Ordering::Acquire);
        for _ in 0..(expected_meter_stride - 1) {
            let _ = eng.next_frame();
        }
        assert_eq!(
            sh.out.mixer_meter_generation.load(Ordering::Acquire),
            gen_start,
            "sr={sr}: meter must not publish before stride {expected_meter_stride}"
        );
        let _ = eng.next_frame();
        assert_eq!(
            sh.out.mixer_meter_generation.load(Ordering::Acquire),
            gen_start + 2,
            "sr={sr}: meter must publish on exact stride {expected_meter_stride}"
        );
    }
}

#[test]
fn mono_dac_downmix_sums_before_clamping_and_master_meters_live_monitor() {
    use crate::audio::input::{process_input_slice, InputMeterState};
    use crate::audio::runtime::{
        overload_fade_frames, render_output_slice_with_elapsed, CallbackWatchdog,
    };
    use crate::audio::shared::SharedChannelMeter;
    use cadence_core::runtime::{AudioInputMode, InputMonitorMode};

    let sr = 48_000u32;
    let score = rack_project(16, Vec::new(), RackPatch::default_synth())
        .compile()
        .unwrap();

    let make_monitored_engine = || {
        let shared = Shared::new_arc();
        shared
            .ctrl
            .input_mode
            .store(AudioInputMode::Stereo.to_u8(), Ordering::Release);
        shared
            .ctrl
            .input_monitor_mode
            .store(InputMonitorMode::On.to_u8(), Ordering::Release);
        let engine = Engine::new(score.clone(), Vec::new(), sr, Arc::clone(&shared));
        let in_state = InputMeterState::new(sr);
        let watchdog = CallbackWatchdog::new();
        (shared, engine, in_state, watchdog)
    };

    let feed_constant_stereo =
        |in_state: &mut InputMeterState, shared: &Shared, frame: [f32; 2], count: usize| {
            let mut interleaved = Vec::with_capacity(count * 2);
            for _ in 0..count {
                interleaved.push(frame[0]);
                interleaved.push(frame[1]);
            }
            process_input_slice(in_state, shared, &interleaved, 2, sr);
        };

    // 1. [1.2, -0.4]: mono DAC (1 ch) sums BEFORE clamping -> exact 0.4 (NOT pre-clamped 0.3),
    //    while stereo DAC (2 ch) clamps each channel independently -> [1.0, -0.4].
    //    Also confirm live monitor exceeding 1.0 latches Master meter `clipped` end-to-end.
    let (sh_mo, mut eng_mo, mut in_mo, mut wd_mo) = make_monitored_engine();
    let (sh_st, mut eng_st, mut in_st, mut wd_st) = make_monitored_engine();
    feed_constant_stereo(&mut in_mo, &sh_mo, [1.2, -0.4], 320);
    feed_constant_stereo(&mut in_st, &sh_st, [1.2, -0.4], 320);

    let frames = 256usize;
    let mut mono = vec![0.0_f32; frames];
    let mut stereo = vec![0.0_f32; frames * 2];
    let fast = || Duration::from_micros(50);

    render_output_slice_with_elapsed(&mut eng_mo, &mut wd_mo, &sh_mo, &mut mono, 1, sr, fast);
    render_output_slice_with_elapsed(&mut eng_st, &mut wd_st, &sh_st, &mut stereo, 2, sr, fast);

    // Past the 1.5 ms (~72-frame) monitor ramp-in, frames 100..256 carry full-gain [1.2, -0.4].
    for f in 100..frames {
        assert!(
            (mono[f] - 0.4).abs() < 1e-5,
            "mono frame {f} must downmix [1.2, -0.4] before clamping to 0.4, got {}",
            mono[f]
        );
        assert!(
            (stereo[f * 2] - 1.0).abs() < 1e-6 && (stereo[f * 2 + 1] - (-0.4)).abs() < 1e-5,
            "stereo frame {f} must clamp per channel to [1.0, -0.4], got [{}, {}]",
            stereo[f * 2],
            stereo[f * 2 + 1]
        );
    }

    let master_meter = sh_mo
        .ctrl
        .mixer_meters
        .iter()
        .filter_map(SharedChannelMeter::read)
        .find(|m| m.channel == ChannelRef::Master)
        .expect("master meter published");
    assert!(
        master_meter.clipped && master_meter.output_peak_hold[0] >= 1.19,
        "Master meter must observe live monitor pushing final output > 1.0: {master_meter:?}"
    );

    // 2. Overload tail fade on mono DAC also stores unclipped stereo in watchdog.tail_stereo,
    //    ramping smoothly from 0.4 down to exact 0.0 without stepping down to 0.3 first.
    feed_constant_stereo(&mut in_mo, &sh_mo, [1.2, -0.4], 320);
    let mut fade_mono = vec![0.0_f32; frames];
    let budget = Duration::from_secs_f64(frames as f64 / f64::from(sr));
    render_output_slice_with_elapsed(
        &mut eng_mo,
        &mut wd_mo,
        &sh_mo,
        &mut fade_mono,
        1,
        sr,
        || budget.mul_f64(5.0),
    );
    assert!(sh_mo.read_health().overloaded);
    let tail_start = frames - overload_fade_frames(sr);
    assert!(
        (fade_mono[tail_start - 1] - 0.4).abs() < 1e-5,
        "pre-fade mono sample must be 0.4, got {}",
        fade_mono[tail_start - 1]
    );
    assert!(
        fade_mono[tail_start] > 0.38,
        "first mono overload-fade sample must start near 0.4 (unclipped tail), got {}",
        fade_mono[tail_start]
    );
    assert_eq!(fade_mono[frames - 1], 0.0);

    // 3. Mono sums exceeding +/-1.0 still clamp cleanly to [-1.0, 1.0].
    for (pair, expected) in [
        ([1.5_f32, 1.5_f32], 1.0_f32),
        ([-1.5_f32, -1.5_f32], -1.0_f32),
    ] {
        let (sh, mut eng, mut in_st, mut wd) = make_monitored_engine();
        feed_constant_stereo(&mut in_st, &sh, pair, 320);
        let mut out = vec![0.0_f32; frames];
        render_output_slice_with_elapsed(&mut eng, &mut wd, &sh, &mut out, 1, sr, fast);
        for (f, &sample) in out.iter().enumerate().take(frames).skip(100) {
            assert_eq!(
                sample, expected,
                "mono sum of {pair:?} at frame {f} must clamp to {expected}, got {sample}"
            );
        }
    }
}

#[test]
fn voice_steal_micro_fade_contributes_to_track_scope() {
    use crate::audio::shared::VOICES;
    use crate::audio::voice_pool::{TriggerRequest, VoicePool, ZoneTriggerCtx};
    use cadence_core::dsp::stereo_mid_f32;

    let sr = 48_000u32;
    let sr_f = f64::from(sr);

    // Track 0: Stereo sampler playing a constant asymmetric [0.8, 0.2] waveform with instant attack.
    let mut track0_rack = RackPatch::default_sampler();
    {
        let smp = sampler_mut(&mut track0_rack);
        smp.path = Some("./dc_stereo.wav".into());
        smp.sample_start = 0;
        smp.sample_end = 512;
        smp.loop_mode = SampleLoopMode::Forward;
        smp.loop_start = 0;
        smp.loop_end = 512;
        smp.one_shot = false;
    }
    {
        let flt = filter_mut(&mut track0_rack);
        flt.cutoff_hz = 20_000.0;
        flt.resonance = 0.0;
    }
    {
        let env = amp_env_mut(&mut track0_rack);
        env.attack_ms = 0.1;
        env.sustain = 1.0;
        env.release_ms = 200.0;
    }

    // Track 1: Synth with 100 ms envelope delay so newly stolen slots output exact silence initially.
    let mut track1_rack = RackPatch::default_synth();
    {
        let env = amp_env_mut(&mut track1_rack);
        env.delay_ms = 100.0;
        env.attack_ms = 50.0;
        env.sustain = 1.0;
    }

    let mut project = TestProject::empty();
    project.bars = 1;
    project
        .mixer
        .channels
        .push(Channel::new(1, ChannelKind::Audio, "Sampler"));
    project
        .mixer
        .channels
        .push(Channel::new(2, ChannelKind::Audio, "Delayed"));
    project.instruments.push(TestInstrument {
        id: 1,
        name: "Sampler".into(),
        rack: track0_rack,
        channel: 1,
    });
    project.instruments.push(TestInstrument {
        id: 2,
        name: "Delayed".into(),
        rack: track1_rack,
        channel: 2,
    });
    let score = project.compile().unwrap();

    let stereo_dc = Arc::new(SampleData {
        path_label: "./dc_stereo.wav".into(),
        resolved_path: std::path::PathBuf::from("dc_stereo.wav"),
        name: "dc_stereo".into(),
        sample_rate: sr,
        channels: 2,
        frames: 512,
        left: vec![0.8_f32; 512].into_boxed_slice(),
        right: Some(vec![0.2_f32; 512].into_boxed_slice()),
        peaks: vec![(0.2, 0.8); 64].into_boxed_slice(),
        meta: SampleMetadata::default(),
    });
    let samples = vec![(module_sample_key(1, 1, 1), stereo_dc)];

    let mut pool = VoicePool::new(sr_f);
    let ctx = ZoneTriggerCtx {
        project: &score,
        samples: &samples,
        sample_rate: sr_f,
        bpm: score.bpm,
        rendered_frames: 0,
    };

    // Trigger one sustained voice on track 0 and advance 64 frames so it is oldest with loud last_output.
    pool.trigger_on_track(
        &ctx,
        &TriggerRequest {
            origin: super::voices::VoiceOrigin::Sequencer,
            inst_index: 0,
            live_key: None,
            midi: 60,
            velocity: 1.0,
            gate_seconds: 10.0,
            seed: 1,
            mod_pos: None,
            locks: &[],
            port_mask: cadence_core::score::PortMask::PitchAndTrig,
            slide: false,
            continuous_gate: false,
            poly_cap: None,
        },
    );
    let mut pre_steal = pool.render_frame(&samples, None);
    for _ in 1..64 {
        pre_steal = pool.render_frame(&samples, None);
    }
    assert!(
        pre_steal.sources[0][0] > 0.2 && pre_steal.sources[0][0] > pre_steal.sources[0][1] * 2.0,
        "expected asymmetric stereo output on track 0 before steal: {:?}",
        pre_steal.sources[0]
    );
    assert!(
        (pre_steal.track_scope[0] - stereo_mid_f32(pre_steal.sources[0])).abs() < 1e-6,
        "active voice track_scope must match stereo_mid_f32"
    );

    // Fill the remaining VOICES - 1 slots with younger voices on track 1, then trigger one more
    // voice on track 1 to steal track 0's oldest voice and arm a track-0 steal micro-fade.
    for i in 0..VOICES {
        pool.trigger_on_track(
            &ctx,
            &TriggerRequest {
                origin: super::voices::VoiceOrigin::Sequencer,
                inst_index: 1,
                live_key: None,
                midi: 60,
                velocity: 1.0,
                gate_seconds: 10.0,
                seed: (i as u32) + 2,
                mod_pos: None,
                locks: &[],
                port_mask: cadence_core::score::PortMask::PitchAndTrig,
                slide: false,
                continuous_gate: false,
                poly_cap: None,
            },
        );
    }
    assert!(
        pool.voices().iter().all(|v| !v.active || v.track != 0),
        "track 0 voice must have been stolen by track 1"
    );

    let expected_fade_frames = usize::from(super::voice_pool::steal_fade_frames(sr_f));
    let mut prev_scope = f32::INFINITY;
    for f in 0..expected_fade_frames {
        let out = pool.render_frame(&samples, None);
        let expected_mid = stereo_mid_f32(out.sources[0]);
        assert!(
            out.track_scope[0] > 0.0,
            "frame {f}: track_scope[0] must remain non-zero throughout steal micro-fade"
        );
        assert!(
            (out.track_scope[0] - expected_mid).abs() < 1e-6,
            "frame {f}: steal fade track_scope[0]={} must equal stereo_mid_f32(sources[0])={expected_mid}",
            out.track_scope[0]
        );
        assert!(
            out.track_scope[0] < prev_scope,
            "frame {f}: steal fade track_scope[0] must decay monotonically ({} vs {prev_scope})",
            out.track_scope[0]
        );
        if f == 0 {
            assert!(
                (out.track_scope[0] - stereo_mid_f32(pre_steal.sources[0])).abs() < 1e-5,
                "first steal-fade frame must start seamlessly at stolen voice mid output"
            );
        }
        prev_scope = out.track_scope[0];
    }

    // After the micro-fade completes, track 0 audio and track_scope both settle to exact 0.0.
    let done = pool.render_frame(&samples, None);
    assert_eq!(done.sources[0], [0.0, 0.0]);
    assert_eq!(done.track_scope[0], 0.0);

    // Live track reorder and removal mid-fade must remap or drop in-flight steal fades cleanly.
    pool.clear_all();
    pool.trigger_on_track(
        &ctx,
        &TriggerRequest {
            origin: super::voices::VoiceOrigin::Sequencer,
            inst_index: 0,
            live_key: None,
            midi: 60,
            velocity: 1.0,
            gate_seconds: 10.0,
            seed: 101,
            mod_pos: None,
            locks: &[],
            port_mask: cadence_core::score::PortMask::PitchAndTrig,
            slide: false,
            continuous_gate: false,
            poly_cap: None,
        },
    );
    for _ in 0..16 {
        pool.render_frame(&samples, None);
    }
    for i in 0..VOICES {
        pool.trigger_on_track(
            &ctx,
            &TriggerRequest {
                origin: super::voices::VoiceOrigin::Sequencer,
                inst_index: 1,
                live_key: None,
                midi: 60,
                velocity: 1.0,
                gate_seconds: 10.0,
                seed: 200 + i as u32,
                mod_pos: None,
                locks: &[],
                port_mask: cadence_core::score::PortMask::PitchAndTrig,
                slide: false,
                continuous_gate: false,
                poly_cap: None,
            },
        );
    }
    let mut swapped = score.clone();
    swapped.instruments.swap(0, 1);
    pool.remap_tracks(&swapped);
    let after_swap = pool.render_frame(&samples, None);
    assert!(
        after_swap.track_scope[1] > 0.0
            && (after_swap.track_scope[1] - stereo_mid_f32(after_swap.sources[1])).abs() < 1e-6,
        "reordered steal fade must follow its track_id to index 1"
    );

    let mut removed = swapped;
    removed.instruments.pop();
    pool.remap_tracks(&removed);
    let after_remove = pool.render_frame(&samples, None);
    assert_eq!(after_remove.sources[1], [0.0, 0.0]);
    assert_eq!(after_remove.track_scope[1], 0.0);
}

#[test]
fn kitchen_sink_render_block_matches_next_frame_bit_exact_and_is_zero_alloc() {
    let sr = 24_000u32;
    let fx = crate::test_fixtures::kitchen_sink_fixture(sr);
    let total_frames = 6_144usize;

    let mut reference = vec![[0.0_f32; 2]; total_frames];
    {
        let shared = Shared::new_arc();
        shared.ctrl.playing.store(true, Ordering::Release);
        let mut engine = Engine::new(fx.score.clone(), fx.samples.clone(), sr, shared);
        crate::mix_engine::tests::assert_no_heap_operations(|| {
            for dst in &mut reference {
                let frame = engine.next_frame();
                assert!(frame[0].is_finite() && frame[1].is_finite());
                *dst = frame;
            }
        });
    }

    assert!(
        reference
            .iter()
            .any(|&[l, r]| l.abs() > 0.1 || r.abs() > 0.1),
        "kitchen-sink reference render must produce audible output"
    );

    for &block_size in &[1usize, 7, 31, 64, 128, 256, 512] {
        let shared = Shared::new_arc();
        shared.ctrl.playing.store(true, Ordering::Release);
        let mut engine = Engine::new(fx.score.clone(), fx.samples.clone(), sr, shared);
        let mut rendered = vec![[0.0_f32; 2]; total_frames];
        crate::mix_engine::tests::assert_no_heap_operations(|| {
            for chunk in rendered.chunks_mut(block_size) {
                engine.render_block(chunk);
            }
        });
        for (i, (&got, &want)) in rendered.iter().zip(reference.iter()).enumerate() {
            assert_eq!(
                [got[0].to_bits(), got[1].to_bits()],
                [want[0].to_bits(), want[1].to_bits()],
                "kitchen-sink block_size={block_size} diverged at frame {i}: got={got:?}, want={want:?}"
            );
        }
    }
}

#[test]
fn kitchen_sink_sleeping_matches_always_awake_across_audio_meters_and_gr() {
    let sr = 24_000u32;
    let fx = crate::test_fixtures::kitchen_sink_fixture(sr);
    let hotswap_score = crate::test_fixtures::kitchen_sink_hotswap_variant(&fx.project, sr);

    // Render all 4 bars (64 steps) with a mid-stream live score hot-swap at step 40.
    let total_steps = 64u64;
    let swap_step = 40u64;

    let run_engine = |disable_sleep: bool| {
        let shared = Shared::new_arc();
        shared.ctrl.playing.store(true, Ordering::Release);
        let mut engine = Engine::new(fx.score.clone(), fx.samples.clone(), sr, shared);
        engine.set_disable_sleep(disable_sleep);

        let mut swapped = false;
        let mut audio = Vec::with_capacity(sr as usize * 8);
        let mut chunk = [[0.0_f32; 2]; 64];

        // Pre-allocate outer Vec outside RT assertion; render steady-state blocks zero-alloc.
        let mut guard_blocks = 0usize;
        while engine.play_step() < total_steps && guard_blocks < 4096 {
            if !swapped && engine.play_step() >= swap_step {
                engine.publish_score_update(hotswap_score.clone());
                swapped = true;
            }
            if !disable_sleep {
                crate::mix_engine::tests::assert_no_heap_operations(|| {
                    engine.render_block(&mut chunk);
                });
            } else {
                engine.render_block(&mut chunk);
            }
            audio.extend_from_slice(&chunk);
            guard_blocks += 1;
        }
        assert!(swapped, "hot-swap must have triggered during 4-bar render");
        assert!(
            engine.play_step() >= total_steps,
            "engine failed to reach step {total_steps}"
        );
        let (channels, effects) = engine.collect_render_telemetry();
        (audio, channels, effects)
    };

    let (sleep_audio, sleep_ch, sleep_fx) = run_engine(false);
    let (awake_audio, awake_ch, awake_fx) = run_engine(true);

    assert_eq!(sleep_audio.len(), awake_audio.len());
    let mut peak = 0.0_f32;
    for (i, (&s, &a)) in sleep_audio.iter().zip(awake_audio.iter()).enumerate() {
        assert!(s[0].is_finite() && s[1].is_finite());
        let err = (s[0] - a[0]).abs().max((s[1] - a[1]).abs());
        peak = peak.max(s[0].abs()).max(s[1].abs());
        assert!(
            err < 1e-5,
            "sleeping vs awake audio diverged at frame {i}: sleep={s:?}, awake={a:?}, err={err}"
        );
    }
    assert!(
        peak > 0.15,
        "kitchen-sink oracle must render audible signal (peak={peak})"
    );

    // Verify channel metering parity (including muted channels' live pre-insert input metering).
    assert_eq!(sleep_ch.len(), awake_ch.len());
    assert!(sleep_ch.len() >= 10);
    for (s, a) in sleep_ch.iter().zip(awake_ch.iter()) {
        assert_eq!(s.channel, a.channel);
        assert_eq!(s.name, a.name);
        assert_eq!(s.hot, a.hot, "channel {} hot mismatch", s.name);
        assert_eq!(s.clipped, a.clipped, "channel {} clipped mismatch", s.name);
        for c in 0..2 {
            assert!(
                (s.input_peak_hold[c] - a.input_peak_hold[c]).abs() < 1e-4,
                "channel {} ch{c} input_peak_hold mismatch: sleep={} awake={}",
                s.name,
                s.input_peak_hold[c],
                a.input_peak_hold[c]
            );
            assert!(
                (s.output_peak_hold[c] - a.output_peak_hold[c]).abs() < 1e-4,
                "channel {} ch{c} output_peak_hold mismatch: sleep={} awake={}",
                s.name,
                s.output_peak_hold[c],
                a.output_peak_hold[c]
            );
        }
    }

    // Verify dynamics gain-reduction telemetry parity across all Compressor & Limiter inserts.
    assert_eq!(sleep_fx.len(), awake_fx.len());
    assert!(
        sleep_fx.len() >= 5,
        "expected >= 5 dynamics devices in kitchen-sink rig, got {}",
        sleep_fx.len()
    );
    for (s, a) in sleep_fx.iter().zip(awake_fx.iter()) {
        assert_eq!(s.device_id, a.device_id);
        assert!(
            (s.max_gr_db - a.max_gr_db).abs() < 1e-3,
            "device {} max_gr_db mismatch: sleep={} awake={}",
            s.device_id,
            s.max_gr_db,
            a.max_gr_db
        );
        assert!(
            (s.avg_gr_db - a.avg_gr_db).abs() < 1e-3,
            "device {} avg_gr_db mismatch: sleep={} awake={}",
            s.device_id,
            s.avg_gr_db,
            a.avg_gr_db
        );
    }
}

#[test]
fn runtime_replace_project_coalesces_rapid_effect_adds_kind_swaps_and_boundary_reloads() {
    use cadence_core::dsp::limiter_lookahead_frames;
    use cadence_core::mixer::{
        ChorusPatch, CompressorPatch, DelayPatch, DrivePatch, EffectKind, EqPatch, FilterPatch,
        LimiterPatch, ReverbPatch,
    };

    let base_proj = rack_project(16, all_notes(16, 1), RackPatch::default_synth());
    let base_score = base_proj.compile().unwrap();
    let rt = AudioRuntime::start_with_samples(base_score, Vec::new(), true).unwrap();
    let sr = rt.sample_rate();
    assert_eq!(rt.snapshot().health.pdc_latency_frames, 0);
    assert!(rt.transport(TransportIntent::Play { playing: true }));
    wait_until(|| rt.snapshot().peak > 0.02);

    // Rapidly publish two non-boundary edits back-to-back so publish_merged coalesces them:
    // Edit 1 adds Delay(10) + Limiter(11); Edit 2 swaps 10 -> Chorus(10), keeps Limiter(11),
    // and adds Reverb(12) + Compressor(13).
    let mut edit1 = base_proj.clone();
    edit1.mixer.channels[0].inserts = vec![
        EffectDevice {
            id: 10,
            name: "Delay".into(),
            bypassed: false,
            kind: EffectKind::Delay(DelayPatch::default()),
        },
        EffectDevice {
            id: 11,
            name: "Lim".into(),
            bypassed: false,
            kind: EffectKind::Limiter(LimiterPatch {
                ceiling_db: -6.0,
                input_drive_db: 9.0,
                release_ms: 40.0,
                mix: 1.0,
            }),
        },
    ];
    let mut edit2 = edit1.clone();
    edit2.mixer.channels[0].inserts[0] = EffectDevice {
        id: 10,
        name: "Chorus".into(),
        bypassed: false,
        kind: EffectKind::Chorus(ChorusPatch::default()),
    };
    edit2.mixer.channels[0].inserts.push(EffectDevice {
        id: 12,
        name: "Verb".into(),
        bypassed: false,
        kind: EffectKind::Reverb(ReverbPatch::default()),
    });
    edit2.mixer.master.inserts.push(EffectDevice {
        id: 13,
        name: "Comp".into(),
        bypassed: false,
        kind: EffectKind::Compressor(CompressorPatch {
            threshold_db: -24.0,
            ratio: 6.0,
            ..CompressorPatch::default()
        }),
    });

    rt.replace_project_with_assets(edit1.compile().unwrap(), None, false)
        .unwrap();
    rt.replace_project_with_assets(edit2.compile().unwrap(), None, false)
        .unwrap();

    let expected_pdc = limiter_lookahead_frames(f64::from(sr)) as u32;
    wait_until(|| {
        let snap = rt.snapshot();
        snap.health.pdc_latency_frames == expected_pdc
            && snap.effect_meters.iter().any(|m| m.device_id == 11)
            && snap.effect_meters.iter().any(|m| m.device_id == 13)
            && snap.peak > 0.01
    });

    // Rapid boundary project reload followed immediately by a non-boundary knob edit while
    // the boundary load may still be queued: must carry forward both sample bank and fresh FX!
    let mut reload_proj = rack_project(16, all_notes(16, 1), RackPatch::default_sampler());
    {
        let smp = sampler_mut(&mut reload_proj.instruments[0].rack);
        smp.path = Some("./test.wav".into());
        smp.sample_start = 0;
        smp.sample_end = 4_800;
        smp.loop_mode = SampleLoopMode::Forward;
        smp.loop_start = 100;
        smp.loop_end = 4_400;
        smp.one_shot = false;
    }
    reload_proj.mixer.channels[0].inserts = vec![
        EffectDevice {
            id: 20,
            name: "Eq".into(),
            bypassed: false,
            kind: EffectKind::Eq(EqPatch {
                hpf_hz: 80.0,
                high_db: 2.0,
                ..EqPatch::default()
            }),
        },
        EffectDevice {
            id: 21,
            name: "Drive".into(),
            bypassed: false,
            kind: EffectKind::Drive(DrivePatch::default()),
        },
        EffectDevice {
            id: 22,
            name: "Filter".into(),
            bypassed: false,
            kind: EffectKind::Filter(FilterPatch::default()),
        },
    ];
    reload_proj.mixer.master.inserts = vec![EffectDevice {
        id: 23,
        name: "MasterLim".into(),
        bypassed: false,
        kind: EffectKind::Limiter(LimiterPatch {
            ceiling_db: -3.0,
            input_drive_db: 6.0,
            release_ms: 40.0,
            mix: 1.0,
        }),
    }];
    let mut reload_tweak = reload_proj.clone();
    reload_tweak.bpm = 132.0;

    let sample = synthetic_sample(4_800, sr, 440.0);
    let bank = vec![(module_sample_key(1, 1, 1), sample)];

    rt.replace_project_with_assets(reload_proj.compile().unwrap(), Some(bank), true)
        .unwrap();
    rt.replace_project_with_assets(reload_tweak.compile().unwrap(), None, false)
        .unwrap();

    wait_until(|| {
        let snap = rt.snapshot();
        snap.health.pdc_latency_frames == expected_pdc
            && snap.effect_meters.iter().any(|m| m.device_id == 23)
            && !snap.effect_meters.iter().any(|m| m.device_id == 11)
            && snap.peak > 0.01
    });
    assert!(rt.snapshot().peak.is_finite());
}

#[test]
fn reconfigure_preserves_transport_step_inside_live_window_and_resumes_audible_playback() {
    use crate::audio::engine::resolve_reconfigure_start_step;
    use crate::audio::shared::unpack_step_position;

    const RING_STEPS: u64 = 1024;
    let build_live_ring_score = |next_step: u64| -> ScoreWindow {
        let half = RING_STEPS / 2;
        let win_start = if next_step >= half {
            (next_step - half) & !15
        } else {
            0
        };
        let mut proj = rack_project(16, all_notes(16, 1), RackPatch::default_synth());
        proj.bars = (RING_STEPS / 16) as usize;
        proj.lanes[0].length_steps = RING_STEPS as u32;
        let mut s = proj.compile().unwrap();
        s.live_window = Some(LiveWindow {
            start: win_start,
            end: win_start + RING_STEPS,
            stop_at: None,
        });
        s
    };

    // Advance past half the live ring so `live_window.start >= RING_STEPS / 2` (512).
    let paused_step = RING_STEPS / 2 + 28;
    let live_score = build_live_ring_score(paused_step);
    let window = live_score.live_window.expect("live score must have window");
    assert!(window.start >= 16);
    assert!(window.contains(paused_step));

    // Simulate a 48 kHz -> 44.1 kHz output device switch while paused at `paused_step`.
    let shared = Shared::new_arc();
    shared.ctrl.sample_rate.store(48_000, Ordering::Release);
    shared.out.next_step.store(paused_step, Ordering::Release);
    let preserved = shared.out.next_step.load(Ordering::Acquire);
    let start_step = resolve_reconfigure_start_step(&live_score, preserved);
    assert_eq!(start_step, paused_step);

    shared.reset_for_reconfigure(start_step);
    assert_eq!(shared.out.next_step.load(Ordering::Acquire), paused_step);
    assert_eq!(
        unpack_step_position(shared.out.step_position.load(Ordering::Acquire)),
        (paused_step, 0.0)
    );

    let mut engine = Engine::new_at_step(
        live_score.clone(),
        Vec::new(),
        44_100,
        start_step,
        Arc::clone(&shared),
    );
    assert_eq!(engine.play_step(), paused_step);

    // Pressing Play immediately produces audible output at 44.1 kHz without waiting for step 0 -> 512.
    assert!(shared.push_transport(TransportIntent::Play { playing: true }));
    engine.poll_controls();
    let mut buf = [[0.0_f32; 2]; 64];
    let mut peak = 0.0_f32;
    for _ in 0..16 {
        engine.render_block(&mut buf);
        for &[l, r] in &buf {
            peak = peak.max(l.abs()).max(r.abs());
        }
    }
    assert!(
        peak > 0.05,
        "playback after 48k -> 44.1k reconfigure must produce immediate audio, got peak={peak}"
    );
    assert!(
        engine.play_step() > paused_step,
        "play_step must advance from preserved step {paused_step}, got {}",
        engine.play_step()
    );

    // Out-of-window fallback: if `preserved_step` lies outside a freshly rewound `live_window`
    // (e.g., user pressed Home while a failed stream couldn't consume Seek(0)), clamp to `window.start`.
    let rewound_score = build_live_ring_score(0);
    let rewound_window = rewound_score.live_window.expect("rewound live window");
    assert_eq!(rewound_window.start, 0);
    let clamped = resolve_reconfigure_start_step(&rewound_score, RING_STEPS + 500);
    assert_eq!(clamped, rewound_window.start);

    shared.reset_for_reconfigure(clamped);
    let mut rewound_engine = Engine::new_at_step(
        rewound_score,
        Vec::new(),
        44_100,
        clamped,
        Arc::clone(&shared),
    );
    assert!(shared.push_transport(TransportIntent::Play { playing: true }));
    rewound_engine.poll_controls();
    let mut rewound_peak = 0.0_f32;
    for _ in 0..16 {
        rewound_engine.render_block(&mut buf);
        for &[l, r] in &buf {
            rewound_peak = rewound_peak.max(l.abs()).max(r.abs());
        }
    }
    assert!(
        rewound_peak > 0.05,
        "clamped start_step must also produce immediate audio, got peak={rewound_peak}"
    );
}

#[test]
fn rack_activity_telemetry_captures_modules_cables_zero_alloc_and_decays() {
    let score = rack_project(16, all_notes(16, 1), RackPatch::default_synth())
        .compile()
        .expect("compile synth score");
    let inst = &score.instruments[0];
    let inst_id = inst.id;
    let zone = &inst.rack.zones[0];
    let zone_id = zone.id;
    assert!(!zone.modules.is_empty());
    assert!(!zone.cables.is_empty());

    let sr = 48_000u32;
    let shared = Shared::new_arc();
    shared.ctrl.playing.store(true, Ordering::Release);
    shared
        .ctrl
        .rack_watch_zone_id
        .store(zone_id, Ordering::Release);
    shared
        .ctrl
        .rack_watch_inst_id
        .store(inst_id, Ordering::Release);
    let mut engine = Engine::new(score.clone(), Vec::new(), sr, Arc::clone(&shared));

    // Render 24 blocks (~32 ms) strictly with zero heap operations while telemetry is active.
    let mut buf = [[0.0_f32; 2]; 64];
    for _ in 0..24 {
        crate::mix_engine::tests::assert_no_heap_operations(|| {
            engine.render_block(&mut buf);
        });
    }

    let snap = engine.rack_activity_snapshot();
    assert!(snap.is_for(inst_id, zone_id));
    assert!(
        snap.module_count > 0 && snap.cable_count > 0,
        "watched active zone must report module and cable telemetry: {snap:?}"
    );
    let max_mod = (0..usize::from(snap.module_count))
        .map(|i| snap.module_peaks[i])
        .fold(0.0_f32, f32::max);
    let max_cable = (0..usize::from(snap.cable_count))
        .map(|i| snap.cable_peaks[i])
        .fold(0.0_f32, f32::max);
    assert!(
        max_mod > 0.05 && max_cable > 0.05,
        "active demo synth must produce live module ({max_mod}) and cable ({max_cable}) peaks"
    );

    // Also verify Shared seqlock publication & reading matches.
    let published = shared.ctrl.rack_activity.read();
    assert!(published.is_for(inst_id, zone_id));
    assert!(published.module_count > 0);

    // Pause and release voices: peaks must decay smoothly toward zero without allocations.
    shared.ctrl.playing.store(false, Ordering::Release);
    engine.voice_pool_release_all_for_test();
    for _ in 0..800 {
        crate::mix_engine::tests::assert_no_heap_operations(|| {
            engine.render_block(&mut buf);
        });
    }
    let decayed = engine.rack_activity_snapshot();
    let decayed_max = (0..usize::from(decayed.module_count))
        .map(|i| decayed.module_peaks[i])
        .fold(0.0_f32, f32::max);
    assert!(
        decayed_max < max_mod * 0.25,
        "decayed module peak ({decayed_max}) must fall well below active peak ({max_mod})"
    );

    // Clearing watch target stops telemetry cleanly.
    shared.ctrl.rack_watch_inst_id.store(0, Ordering::Release);
    for _ in 0..8 {
        engine.render_block(&mut buf);
    }
    assert!(!engine.rack_activity_snapshot().is_active());
    assert!(!shared.ctrl.rack_activity.read().is_active());

    // Offline render helper produces authentic live telemetry for the same zone.
    let offline = render_rack_activity_snapshot(&score, Vec::new(), sr, 0, 2, inst_id, zone_id)
        .expect("offline rack activity snapshot");
    assert!(offline.is_for(inst_id, zone_id));
    let offline_max = (0..usize::from(offline.module_count))
        .map(|i| offline.module_peaks[i])
        .fold(0.0_f32, f32::max);
    assert!(
        offline_max > 0.05,
        "offline capture must report live module peaks, got {offline_max}"
    );
}

#[test]
fn dry_track_waveform_captures_active_rack_audio_and_zeroes_during_rests() {
    let mut bass_rack = RackPatch::acid_303();
    bass_rack.zones[0].voice.voice_mode = VoiceMode::Mono;
    bass_rack.zones[0].voice.legato = true;
    for m in &mut bass_rack.zones[0].modules {
        if let ModuleKind::Env(e) = &mut m.kind {
            e.attack_ms = 1.0;
            e.sustain = 0.85;
            e.release_ms = 10.0;
        }
    }

    // Step 0 plays a short staccato note (0.4 steps = 50 ms at 120 BPM + 10 ms release),
    // followed by 7.6 steps (~950 ms) of silence.
    let staccato = NoteEvent::degree(0, -7).with_velocity(1.0).with_gate(0.4);
    let mut proj = rack_project(8, vec![staccato], bass_rack);
    proj.mixer
        .channels
        .push(Channel::new(2, ChannelKind::Audio, "Idle"));
    proj.instruments.push(TestInstrument {
        id: 2,
        name: "Idle Rack".into(),
        rack: RackPatch::default_synth(),
        channel: 2,
    });
    let bass_id = proj.instruments[0].id;
    let idle_id = proj.instruments[1].id;
    let bass_ch = ChannelRef::Channel(proj.instruments[0].channel);
    let score = proj.compile().expect("compile dry scope project");

    // 1. Deterministic RT-safe engine check: peak-preserving ~170 ms ring captures active
    //    audio with zero heap allocations, preserves peaks across a ~40 ms staccato gap,
    //    maintains zero crosstalk onto the idle track, and settles to exact 0.0 during a
    //    prolonged gated rest (>200 ms) while the channel meter hold stays active.
    let sr = 48_000u32;
    let shared = Shared::new_arc();
    shared.ctrl.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score.clone(), Vec::new(), sr, Arc::clone(&shared));

    let read_chronological_track = |track_idx: usize| -> Vec<f32> {
        let end = shared.out.track_wave_write.load(Ordering::Acquire);
        let mut out = vec![0.0_f32; crate::audio::shared::WAVE_SAMPLES];
        Shared::read_wave_ring(&shared.ctrl.track_waveform[track_idx], end, &mut out);
        out
    };

    // (a1) Active audio: render 24 * 64 = 1536 frames (~32 ms into active step 0).
    let mut buf = [[0.0_f32; 2]; 64];
    for _ in 0..24 {
        crate::mix_engine::tests::assert_no_heap_operations(|| {
            engine.render_block(&mut buf);
        });
    }
    assert_eq!(shared.out.track_count.load(Ordering::Acquire), 2);
    assert_eq!(shared.ctrl.track_ids[0].load(Ordering::Relaxed), bass_id);
    assert_eq!(shared.ctrl.track_ids[1].load(Ordering::Relaxed), idle_id);
    let active_bass = read_chronological_track(0);
    let active_idle = read_chronological_track(1);
    let bass_peak = active_bass.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
    let idle_peak = active_idle.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
    assert!(
        bass_peak > 0.05,
        "active Rack instrument must populate dry track_waveform, got peak={bass_peak}"
    );
    assert_eq!(
        idle_peak, 0.0,
        "silent sibling instrument must remain zero without crosstalk"
    );
    // Chronological order: at ~32 ms (~48 ring samples written), oldest slots are 0.0 and newest hold audio.
    assert!(
        active_bass[..128].iter().all(|&s| s == 0.0),
        "oldest ring half must still be 0.0 after ~32 ms of playback"
    );
    assert!(
        active_bass[224..]
            .iter()
            .fold(0.0_f32, |acc, &s| acc.max(s.abs()))
            > 0.05,
        "newest ring tail must hold active dry audio"
    );

    // (a2) Staccato gap (~44 ms after the 50 ms gate + 10 ms Amp Env release):
    // Render 54 * 64 = 3456 more frames (total 4992 frames = 104 ms).
    for _ in 0..54 {
        crate::mix_engine::tests::assert_no_heap_operations(|| {
            engine.render_block(&mut buf);
        });
    }
    let live_block_peak = buf
        .iter()
        .fold(0.0_f32, |acc, &[l, r]| acc.max(l.abs()).max(r.abs()));
    assert!(
        live_block_peak < 1e-3,
        "staccato note must be silent ~44 ms past release, got live block peak={live_block_peak}"
    );
    let gap_bass = read_chronological_track(0);
    let earlier_peak = gap_bass[..196]
        .iter()
        .fold(0.0_f32, |acc, &s| acc.max(s.abs()));
    let newest_gap_peak = gap_bass[208..]
        .iter()
        .fold(0.0_f32, |acc, &s| acc.max(s.abs()));
    assert!(
        earlier_peak > 0.05,
        "peak-preserving ~170 ms dry scope must retain peak across a ~44 ms staccato gap, got {earlier_peak}"
    );
    assert!(
        newest_gap_peak < 1e-3,
        "newest ~32 ms of the staccato gap must have decayed into silence, got {newest_gap_peak}"
    );

    // (b) Prolonged gated rest (>200 ms after voice retirement):
    // Wait for the Out DC-blocker tail to retire the voice, then render 200 ms (> 170.7 ms window)
    // of inactive frames so every ring slot shifts cleanly to exact 0.0 while the channel's
    // ballistic meter peak hold remains active.
    let mut retire_blocks = 0usize;
    while engine.voices().iter().any(|v| v.active) && retire_blocks < 250 {
        engine.render_block(&mut buf);
        retire_blocks += 1;
    }
    assert!(
        engine.voices().iter().all(|v| !v.active),
        "voice must retire during rest before next bar"
    );
    // Render 150 * 64 = 9600 frames (200.0 ms > 170.67 ms ring window) with active_mask == 0.
    for _ in 0..150 {
        crate::mix_engine::tests::assert_no_heap_operations(|| {
            engine.render_block(&mut buf);
        });
    }
    let rest_bass = read_chronological_track(0);
    assert!(
        rest_bass.iter().all(|&s| s == 0.0),
        "dry track_waveform must settle to exact 0.0 after >200 ms rest, got peak={}",
        rest_bass.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()))
    );
    let ch_meter = shared
        .ctrl
        .mixer_meters
        .iter()
        .filter_map(crate::audio::shared::SharedChannelMeter::read)
        .find(|m| m.channel == bass_ch)
        .expect("bass channel meter");
    assert!(
        ch_meter.output_peak_hold[0].max(ch_meter.output_peak_hold[1]) > 0.05,
        "channel meter peak hold remains active during rest while dry scope is flat: {ch_meter:?}"
    );

    // (c) End-to-end lock-free AudioRuntime::snapshot() seqlock & chronological order verification.
    let rt = AudioRuntime::start_with_samples(score, Vec::new(), true).unwrap();
    assert!(rt.transport(TransportIntent::Play { playing: true }));
    let mut observed_non_zero = false;
    let mut observed_chronological_decay = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let snap = rt.snapshot();
        let wave = snap.track_waveform(bass_id);
        if wave.len() == crate::audio::shared::WAVE_SAMPLES {
            let peak = wave.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
            if peak > 0.05 {
                observed_non_zero = true;
                let earlier = wave[..crate::audio::shared::WAVE_SAMPLES - 32]
                    .iter()
                    .fold(0.0_f32, |acc, &s| acc.max(s.abs()));
                let newest_tail_peak = wave[crate::audio::shared::WAVE_SAMPLES - 16..]
                    .iter()
                    .fold(0.0_f32, |acc, &s| acc.max(s.abs()));
                if earlier > 0.05 && newest_tail_peak < 1e-3 {
                    observed_chronological_decay = true;
                    break;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        observed_non_zero,
        "AudioRuntime::snapshot().track_waveform(bass_id) must deliver non-zero dry samples"
    );
    assert!(
        observed_chronological_decay,
        "AudioRuntime::snapshot().track_waveform(bass_id) must order samples chronologically (older peak before newer silence)"
    );
}

#[test]
fn section_tempo_map_shifts_onsets_and_updates_synced_delay_and_lfo_zero_alloc() {
    use cadence_core::mixer::{DelayMode, DelayPatch, EffectKind};
    use cadence_core::rack::{LfoModule, LfoShape};

    // At 16 kHz:
    // - Bar 1 (steps 0..16) @ 120 BPM: 1 step = 0.125 s = 2000 frames exact -> 32_000 frames.
    // - Bar 2 (steps 16..32) @ 150 BPM: 1 step = 0.100 s = 1600 frames exact -> 25_600 frames.
    // Total = 57_600 frames exact (vs 64_000 frames if constant 120 BPM).
    let sr = 16_000u32;
    let step_bpm: Vec<f64> = (0..32)
        .map(|s| if s < 16 { 120.0 } else { 150.0 })
        .collect();

    // Crisp percussive synth so onset and delay echo frames are razor-sharp.
    let mut perc_rack = RackPatch::default_synth();
    {
        let env = amp_env_mut(&mut perc_rack);
        env.attack_ms = 0.2;
        env.decay_ms = 12.0;
        env.sustain = 0.0;
        env.release_ms = 5.0;
    }

    // 1. Offline WAV schedule & frame timing across 120 -> 150 BPM section boundary
    //    (including downbeats AND a fractional sub-step offset inside the 150 BPM bar).
    let onset_events = vec![
        note(0, 1).with_velocity(0.95).with_gate(0.2),
        note(4, 1).with_velocity(0.95).with_gate(0.2),
        note(16, 1).with_velocity(0.95).with_gate(0.2),
        note(20, 1).with_velocity(0.95).with_gate(0.2),
        note(24, 1)
            .with_offset(0.5)
            .with_velocity(0.95)
            .with_gate(0.2),
    ];
    let mut onset_proj = rack_project(32, onset_events, perc_rack.clone());
    onset_proj.step_bpm = step_bpm.clone();
    let onset_score = onset_proj.compile().unwrap();
    assert_eq!(onset_score.step_bpm.len(), 32);
    assert!((onset_score.bpm_at(0) - 120.0).abs() < 1e-6);
    assert!((onset_score.bpm_at(16) - 150.0).abs() < 1e-6);

    let (report, frames) =
        render_schedule_f32(&[(0, &onset_score)], 0, 32, Vec::new(), sr).unwrap();
    assert_eq!(
        report.frames, 57_600,
        "2-bar render (120 -> 150 BPM) must total 32_000 + 25_600 = 57_600 frames"
    );
    assert_eq!(frames.len(), 57_600);

    let first_onset_in = |start: usize, end: usize| -> Option<usize> {
        (start..end).find(|&i| frames[i][0].abs().max(frames[i][1].abs()) > 0.02)
    };
    let max_in = |start: usize, end: usize| -> f32 {
        frames[start..end]
            .iter()
            .fold(0.0_f32, |acc, f| acc.max(f[0].abs()).max(f[1].abs()))
    };
    let step4_onset = first_onset_in(7_900, 8_100).expect("step 4 onset");
    let step16_onset = first_onset_in(31_900, 32_100).expect("step 16 onset");
    let step20_onset = first_onset_in(38_300, 38_500).expect("step 20 onset at 150 BPM");
    let step24_half_onset =
        first_onset_in(45_500, 45_700).expect("step 24 + 0.5 offset onset at 150 BPM");
    assert!(
        step4_onset.abs_diff(8_000) <= 2,
        "step 4 @ 120 BPM expected near frame 8000, got {step4_onset}"
    );
    assert!(
        step16_onset.abs_diff(32_000) <= 2,
        "step 16 boundary expected near frame 32000, got {step16_onset}"
    );
    assert!(
        step20_onset.abs_diff(38_400) <= 2,
        "step 20 @ 150 BPM expected near frame 38400 (not 40000), got {step20_onset}"
    );
    assert!(
        max_in(39_900, 40_100) < 0.005,
        "frame 40000 (old 120 BPM grid) must be silent after tempo shifted to 150 BPM"
    );
    assert!(
        step24_half_onset.abs_diff(45_600) <= 2,
        "step 24 + 0.5 @ 150 BPM expected near frame 45600, got {step24_half_onset}"
    );

    // 2. Tempo-synced Delay (100% wet, 2-step echo) updates tap time from 4000 -> 3200 frames
    //    across the 120 -> 150 BPM boundary with zero RT heap allocations!
    let delay_events = vec![
        note(0, 1).with_velocity(0.95).with_gate(0.2), // frame 0 -> 120 BPM 2-step echo at 4_000
        note(18, 1).with_velocity(0.95).with_gate(0.2), // frame 35_200 -> 150 BPM 2-step echo at 38_400 (not 39_200!)
    ];
    let mut delay_proj = rack_project(32, delay_events, perc_rack);
    delay_proj.mixer.channels[0].inserts.push(EffectDevice {
        id: 501,
        name: "SyncDelay".into(),
        bypassed: false,
        kind: EffectKind::Delay(DelayPatch {
            mode: DelayMode::Stereo,
            steps: 2.0,
            feedback: 0.0,
            mix: 1.0,
        }),
    });
    delay_proj.step_bpm = step_bpm.clone();
    let delay_score = delay_proj.compile().unwrap();

    let shared_delay = Shared::new_arc();
    shared_delay.ctrl.playing.store(true, Ordering::Release);
    let mut delay_engine = Engine::new(delay_score, Vec::new(), sr, Arc::clone(&shared_delay));
    let mut delay_out = vec![[0.0_f32; 2]; 57_600];
    let mut bpm_at_bar1 = 0.0_f64;
    let mut bpm_at_bar2 = 0.0_f64;
    crate::mix_engine::tests::assert_no_heap_operations(|| {
        let mut pos = 0usize;
        while pos < delay_out.len() {
            let chunk = (delay_out.len() - pos).min(64);
            delay_engine.render_block(&mut delay_out[pos..pos + chunk]);
            if pos == 1_024 {
                bpm_at_bar1 =
                    f64::from_bits(shared_delay.out.active_bpm_bits.load(Ordering::Acquire));
            }
            if pos == 33_024 {
                bpm_at_bar2 =
                    f64::from_bits(shared_delay.out.active_bpm_bits.load(Ordering::Acquire));
            }
            pos += chunk;
        }
    });
    assert!(
        (bpm_at_bar1 - 120.0).abs() < 1e-6 && (bpm_at_bar2 - 150.0).abs() < 1e-6,
        "active_bpm telemetry must follow section tempo: bar1={bpm_at_bar1}, bar2={bpm_at_bar2}"
    );
    let delay_onset_in = |start: usize, end: usize| -> Option<usize> {
        (start..end).find(|&i| delay_out[i][0].abs().max(delay_out[i][1].abs()) > 0.02)
    };
    let delay_max_in = |start: usize, end: usize| -> f32 {
        delay_out[start..end]
            .iter()
            .fold(0.0_f32, |acc, f| acc.max(f[0].abs()).max(f[1].abs()))
    };
    let echo1 = delay_onset_in(3_900, 4_100).expect("120 BPM 2-step echo at frame 4000");
    let echo2 = delay_onset_in(38_300, 38_500).expect("150 BPM 2-step echo at frame 38400");
    assert!(
        echo1.abs_diff(4_000) <= 4,
        "120 BPM 2-step delay echo expected near frame 4000, got {echo1}"
    );
    assert!(
        echo2.abs_diff(38_400) <= 4,
        "150 BPM 2-step delay echo expected near frame 38400, got {echo2}"
    );
    assert!(
        delay_max_in(39_100, 39_400) < 0.005,
        "old 120 BPM echo slot (frame 39200) must stay quiet after tempo shifted to 150 BPM"
    );

    // 3. Tempo-synced LfoNode inside a single continuous ringing voice accelerates smoothly
    //    from 8 Hz (120 BPM, 1-step square LFO) to 10 Hz (150 BPM) with zero RT allocations!
    let lfo_rack = RackPatch {
        kit_name: String::new(),
        zones: vec![RackZone {
            id: 1,
            name: "SyncedLfo".into(),
            low_midi: 0,
            high_midi: 127,
            root_midi: 60,
            low_vel: 0.0,
            high_vel: 1.0,
            gain_db: 0.0,
            pan: 0.0,
            choke_group: None,
            choke_scope_id: None,
            voice: VoiceSettings::default(),
            modules: vec![
                RackModule::new(
                    1,
                    "Carrier",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 1_000.0,
                        level: 0.8,
                        ..VcoModule::default()
                    }),
                ),
                RackModule::new(
                    2,
                    "SyncLfo",
                    ModuleKind::Lfo(LfoModule {
                        shape: LfoShape::Square,
                        rate_hz: 1.0,
                        sync: true,
                        division_steps: 1.0,
                        retrigger: true,
                        bipolar: false,
                    }),
                ),
                RackModule::new(
                    3,
                    "GateVca",
                    ModuleKind::Vca(VcaModule {
                        gain: 1.0,
                        bias: 0.0,
                    }),
                ),
                RackModule::new(4, "Out", ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![
                PatchCable::new(1, 1, 3, InPort::In, 1.0),
                PatchCable::new(2, 2, 3, InPort::Cv, 1.0),
                PatchCable::new(3, 3, 4, InPort::In, 1.0),
            ],
        }],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
    };
    let held_note = note(0, 1).with_velocity(1.0).with_gate(32.0);
    let mut lfo_proj = rack_project(32, vec![held_note], lfo_rack);
    lfo_proj.step_bpm = step_bpm;
    let lfo_score = lfo_proj.compile().unwrap();

    let shared_lfo = Shared::new_arc();
    shared_lfo.ctrl.playing.store(true, Ordering::Release);
    let mut lfo_engine = Engine::new(lfo_score, Vec::new(), sr, Arc::clone(&shared_lfo));
    let mut lfo_out = vec![[0.0_f32; 2]; 57_600];
    crate::mix_engine::tests::assert_no_heap_operations(|| {
        let mut pos = 0usize;
        while pos < lfo_out.len() {
            let chunk = (lfo_out.len() - pos).min(64);
            lfo_engine.render_block(&mut lfo_out[pos..pos + chunk]);
            pos += chunk;
        }
    });

    // Count rising gate edges (OFF -> ON across 64-frame RMS windows) over equal 1.0 s spans:
    // - Bar 1 (frames 4_000..20_000, 1.0 s @ 120 BPM): 8.0 Hz -> 8 cycles!
    // - Bar 2 (frames 36_000..52_000, 1.0 s @ 150 BPM): 10.0 Hz -> 10 cycles!
    let count_lfo_edges = |start: usize, len: usize| -> usize {
        let win = 64usize;
        let mut prev_on = false;
        let mut edges = 0usize;
        let mut i = start;
        while i + win <= start + len {
            let peak = lfo_out[i..i + win]
                .iter()
                .fold(0.0_f32, |acc, f| acc.max(f[0].abs()));
            let on = peak > 0.1;
            if on && !prev_on {
                edges += 1;
            }
            prev_on = on;
            i += win;
        }
        edges
    };
    let bar1_cycles = count_lfo_edges(4_000, 16_000);
    let bar2_cycles = count_lfo_edges(36_000, 16_000);
    assert_eq!(
        bar1_cycles, 8,
        "synced 1-step LFO must run at 8 Hz during 120 BPM bar 1, got {bar1_cycles} cycles/s"
    );
    assert_eq!(
        bar2_cycles, 10,
        "same ringing voice's synced LFO must accelerate to 10 Hz during 150 BPM bar 2, got {bar2_cycles} cycles/s"
    );
}

#[test]
fn lane_triggered_sidechain_duck_triggers_only_from_source_lane_on_shared_instrument() {
    use cadence_core::mixer::Duck;

    // 120 BPM @ 16 kHz -> 1 step = 2000 frames (125 ms).
    // Two lanes (`KickLane` = id 1, `HatLane` = id 2) share Instrument 1 ("SharedKit").
    // Only `KickLane` (id 1) drives the sidechain Duck on Instrument 2's Channel 2 ("Pad")!
    let sr = 16_000u32;
    let mut p = TestProject::empty();
    p.bpm = 120.0;
    p.bars = 1;
    p.end = EndRule::Loop;
    p.mixer.master.strip.gain = 1.0;

    // Silence Channel 1 strip gain so Master output reflects strictly Channel 2 ("Pad"),
    // while Instrument 1 still triggers every score event and its lane duck triggers.
    let mut ch_kit = Channel::new(1, ChannelKind::Audio, "Kit");
    ch_kit.strip.gain = 0.0;
    let ch_pad = Channel::new(2, ChannelKind::Audio, "Pad");
    p.mixer.channels = vec![ch_kit, ch_pad];

    let pad_rack = RackPatch {
        kit_name: String::new(),
        zones: vec![RackZone {
            id: 1,
            name: "SteadyPad".into(),
            low_midi: 0,
            high_midi: 127,
            root_midi: 60,
            low_vel: 0.0,
            high_vel: 1.0,
            gain_db: 0.0,
            pan: 0.0,
            choke_group: None,
            choke_scope_id: None,
            voice: VoiceSettings::default(),
            modules: vec![
                RackModule::new(
                    1,
                    "Osc",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Sine,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 400.0,
                        level: 0.8,
                        ..VcoModule::default()
                    }),
                ),
                RackModule::new(2, "Out", ModuleKind::Out(OutModule::default())),
            ],
            cables: vec![PatchCable::new(1, 1, 2, InPort::In, 1.0)],
        }],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
    };
    p.instruments = vec![
        TestInstrument {
            id: 1,
            name: "SharedKit".into(),
            rack: RackPatch::default_synth(),
            channel: 1,
        },
        TestInstrument {
            id: 2,
            name: "Pad".into(),
            rack: pad_rack,
            channel: 2,
        },
    ];

    p.lanes = vec![
        TestLane {
            id: 1,
            inst_id: 1,
            start_step: 0,
            length_steps: 16,
            pattern_steps: 16,
            events: vec![
                NoteEvent::midi(0, drum_midi::BD).with_velocity(0.95),
                NoteEvent::midi(8, drum_midi::BD).with_velocity(0.95),
                NoteEvent::midi(14, drum_midi::BD)
                    .with_offset(0.5)
                    .with_velocity(0.95),
            ],
        },
        TestLane {
            id: 2,
            inst_id: 1,
            start_step: 0,
            length_steps: 16,
            pattern_steps: 16,
            events: vec![
                NoteEvent::midi(4, drum_midi::CH).with_velocity(0.9),
                NoteEvent::midi(12, drum_midi::CH).with_velocity(0.9),
            ],
        },
        TestLane {
            id: 3,
            inst_id: 2,
            start_step: 0,
            length_steps: 16,
            pattern_steps: 16,
            events: vec![NoteEvent::midi(0, 60).with_velocity(1.0).with_gate(16.0)],
        },
    ];

    p.mixer.ducks.push(Duck {
        id: 1,
        name: "KickDuckPad".into(),
        source_lane: 1,
        target: ChannelRef::Channel(2),
        depth: 0.85,
        recovery_ms: 80.0,
    });

    let score = p.compile().unwrap();
    // Confirm both lanes compiled onto inst_idx 0 with distinct lane_id tags.
    assert!(score
        .step_events(0)
        .iter()
        .any(|e| e.inst_idx == 0 && e.lane_id == Some(1)));
    assert!(score
        .step_events(4)
        .iter()
        .any(|e| e.inst_idx == 0 && e.lane_id == Some(2)));
    assert!(score
        .step_events(14)
        .iter()
        .any(|e| e.inst_idx == 0 && e.lane_id == Some(1) && (e.offset - 0.5).abs() < 1e-4));

    let shared = Shared::new_arc();
    shared.ctrl.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));
    let mut out = vec![[0.0_f32; 2]; 32_000];
    crate::mix_engine::tests::assert_no_heap_operations(|| {
        let mut pos = 0usize;
        while pos < out.len() {
            let chunk = (out.len() - pos).min(64);
            engine.render_block(&mut out[pos..pos + chunk]);
            pos += chunk;
        }
    });

    let peak_in = |start: usize, end: usize| -> f32 {
        out[start..end]
            .iter()
            .fold(0.0_f32, |acc, f| acc.max(f[0].abs()))
    };
    // Unducked steady reference at step 3 (frames 6_000..7_000, well past 80 ms recovery of step 0).
    let steady = peak_in(6_000, 7_000);
    assert!(steady > 0.4, "steady Pad tone must be strong: {steady}");

    // Step 0 & step 8 (KickLane, source_lane == 1) MUST strongly duck Channel 2!
    // 400 Hz sine has period 40 frames @ 16 kHz, so [40..120] spans 2 full cycles right at the duck trough.
    let duck_step0 = peak_in(40, 120);
    let duck_step8 = peak_in(16_040, 16_120);
    assert!(
        duck_step0 < steady * 0.35,
        "KickLane hit at step 0 must duck Pad: duck={duck_step0}, steady={steady}"
    );
    assert!(
        duck_step8 < steady * 0.35,
        "KickLane hit at step 8 must duck Pad: duck={duck_step8}, steady={steady}"
    );

    // Step 4 & step 12 (HatLane, lane_id == 2 on the SAME Instrument 1) MUST NOT duck Channel 2!
    let hat_step4 = peak_in(8_040, 8_240);
    let hat_step12 = peak_in(24_040, 24_240);
    assert!(
        (hat_step4 - steady).abs() < steady * 0.02,
        "HatLane (shared instrument, non-source lane) at step 4 must NOT duck Pad: hat={hat_step4}, steady={steady}"
    );
    assert!(
        (hat_step12 - steady).abs() < steady * 0.02,
        "HatLane (shared instrument, non-source lane) at step 12 must NOT duck Pad: hat={hat_step12}, steady={steady}"
    );

    // Sub-step KickLane hit at step 14 + offset 0.5 (frame 29_000) MUST trigger duck via fire_due_sub_events!
    let before_sub = peak_in(28_600, 28_950);
    let after_sub = peak_in(29_040, 29_120);
    assert!(
        (before_sub - steady).abs() < steady * 0.02,
        "Pad must remain steady right before sub-step KickLane hit: before={before_sub}, steady={steady}"
    );
    assert!(
        after_sub < steady * 0.35,
        "sub-step KickLane hit at step 14.5 must duck Pad: after={after_sub}, steady={steady}"
    );
}

#[test]
fn audition_routes_post_mute_cue_bus_with_dry_scope_while_live_one_shot_respects_mute() {
    let sr = 16_000;
    let mut p = TestProject::empty();
    p.bpm = 120.0;
    p.bars = 1;
    p.mixer.master.strip.gain = 1.0;
    let ch = Channel::new(1, ChannelKind::Audio, "MutedLead");
    p.mixer.channels.push(ch);
    p.mixer
        .flags
        .set_channel_muted(ChannelRef::Channel(1), true)
        .unwrap();
    let mut rack = RackPatch::default_synth();
    for m in &mut rack.zones[0].modules {
        if let ModuleKind::Env(env) = &mut m.kind {
            env.attack_ms = 1.0;
            env.decay_ms = 200.0;
            env.sustain = 0.8;
            env.release_ms = 50.0;
        }
    }
    p.instruments.push(TestInstrument {
        id: 1,
        name: "Lead".into(),
        rack,
        channel: 1,
    });
    let score = p.compile().unwrap();

    // 1. LiveOneShot on muted channel stays silent on Master output.
    let shared_one_shot = Shared::new_arc();
    let mut engine_one_shot =
        Engine::new(score.clone(), Vec::new(), sr, Arc::clone(&shared_one_shot));
    shared_one_shot.push_event_for_id(
        PackedRtEvent::LiveNoteOn {
            track_index: 0,
            midi: 69,
            velocity: 1.0,
            sustain: false,
        },
        1,
    );
    engine_one_shot.poll_controls();
    let mut out = vec![[0.0_f32; 2]; 1024];
    for chunk in out.chunks_mut(64) {
        engine_one_shot.render_block(chunk);
    }
    let one_shot_peak = out
        .iter()
        .fold(0.0_f32, |acc, f| acc.max(f[0].abs()).max(f[1].abs()));
    assert!(
        one_shot_peak < 1e-5,
        "LiveOneShot must respect channel mute and NOT route onto Cue bus: peak={one_shot_peak}"
    );

    // 2. Audition score (`audition_mode = true`) on the same muted channel IS audible via
    //    post-mute Cue bus AND populates dry `track_waveform` scope!
    p.lanes.push(TestLane {
        id: 1,
        inst_id: 1,
        start_step: 0,
        length_steps: 16,
        pattern_steps: 16,
        events: vec![note(0, 9)],
    });
    let aud_score = p.compile().unwrap();
    let shared_aud = Shared::new_arc();
    let mut engine_aud = Engine::new(score, Vec::new(), sr, Arc::clone(&shared_aud));
    shared_aud.ctrl.project_slot.publish(ProjectPublication {
        project: Some(Box::new(aud_score)),
        samples: None,
        prepared_effects: Vec::new(),
        retired_effects: Vec::with_capacity(cadence_core::mixer::MAX_EFFECT_DEVICES),
        generation: 0,
        audition_mode: Some(true),
        audition_generation: Some(1),
    });
    shared_aud.ctrl.playing.store(true, Ordering::Release);
    engine_aud.poll_controls();
    let mut aud_out = vec![[0.0_f32; 2]; 1024];
    for chunk in aud_out.chunks_mut(64) {
        engine_aud.render_block(chunk);
    }
    let aud_peak = aud_out
        .iter()
        .fold(0.0_f32, |acc, f| acc.max(f[0].abs()).max(f[1].abs()));
    assert!(
        aud_peak > 0.05,
        "Audition on muted channel must be audible via post-mute Cue bus: peak={aud_peak}"
    );
    let track_scope_peak = (0..super::shared::WAVE_SAMPLES).fold(0.0_f32, |acc, i| {
        let bits = shared_aud.ctrl.track_waveform[0][i].load(Ordering::Relaxed);
        acc.max(f32::from_bits(bits).abs())
    });
    assert!(
        track_scope_peak > 0.05,
        "Audition via post-mute Cue bus must still feed dry per-voice track_waveform scope: peak={track_scope_peak}"
    );
}

#[test]
fn slow_attack_audition_uses_attack_aware_gate_and_silence_zeroes_waveform_rings() {
    let sr = 16_000;
    let mut p = TestProject::empty();
    p.bpm = 120.0;
    p.bars = 1;
    p.mixer.master.strip.gain = 1.0;
    p.mixer
        .channels
        .push(Channel::new(1, ChannelKind::Audio, "Pad"));
    let mut rack = RackPatch::default_synth();
    for m in &mut rack.zones[0].modules {
        if let ModuleKind::Env(env) = &mut m.kind {
            env.attack_ms = 500.0;
            env.decay_ms = 200.0;
            env.sustain = 0.9;
            env.release_ms = 100.0;
        }
    }
    p.instruments.push(TestInstrument {
        id: 1,
        name: "SlowPad".into(),
        rack,
        channel: 1,
    });
    let score = p.compile().unwrap();
    let shared = Shared::new_arc();
    let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));

    shared.push_event_for_id(
        PackedRtEvent::LiveNoteOn {
            track_index: 0,
            midi: 60,
            velocity: 1.0,
            sustain: false,
        },
        1,
    );
    engine.poll_controls();
    // Render 0.60 s (9_600 frames): well past the old hardcoded 0.22 s gate.
    // Attack-aware gating keeps the note gated past its 500 ms attack peak.
    let mut out = vec![[0.0_f32; 2]; 9_600];
    for chunk in out.chunks_mut(64) {
        engine.render_block(chunk);
    }
    let early_peak = out[0..3_200]
        .iter()
        .fold(0.0_f32, |acc, f| acc.max(f[0].abs()).max(f[1].abs()));
    let late_peak = out[7_200..9_600]
        .iter()
        .fold(0.0_f32, |acc, f| acc.max(f[0].abs()).max(f[1].abs()));
    assert!(
        late_peak > early_peak * 1.4 && late_peak > 0.1,
        "slow-attack audition must stay gated through attack ramp: early={early_peak}, late={late_peak}"
    );
    assert!(
        shared.out.wave_write.load(Ordering::Relaxed) > 0,
        "waveform ring should have received samples before silence_in_place"
    );

    // Silence must zero both Master and per-track waveform rings cleanly.
    engine.silence_in_place();
    assert_eq!(shared.out.wave_write.load(Ordering::Relaxed), 0);
    assert_eq!(shared.out.track_wave_write.load(Ordering::Relaxed), 0);
    let residual_master = (0..super::shared::WAVE_SAMPLES).fold(0.0_f32, |acc, i| {
        acc.max(f32::from_bits(shared.ctrl.waveform[i].load(Ordering::Relaxed)).abs())
    });
    let residual_track = (0..super::shared::WAVE_SAMPLES).fold(0.0_f32, |acc, i| {
        acc.max(f32::from_bits(shared.ctrl.track_waveform[0][i].load(Ordering::Relaxed)).abs())
    });
    assert_eq!(residual_master, 0.0);
    assert_eq!(residual_track, 0.0);
}

#[test]
fn transport_stop_decays_reverb_tails_honestly_to_silence_and_latches_clips_until_clear_clips() {
    use cadence_core::graph::{
        BusSpec, CombineMode, InPort, NodeBody, NoteSpan, NotesSpec, OutPort, PitchSpec, Project,
        WireCurve, WirePayload,
    };
    use cadence_core::mixer::{ChannelRef, ReverbPatch};
    use cadence_core::music::EndRule;
    use cadence_core::rack::{EnvModule, VcaModule, VcoModule, Waveform};

    let sr = 16_000_u32;
    let mut project = Project::new("Honest Stop Metering");
    project.meta.bpm = 120.0;
    project.meta.end_rule = EndRule::Loop;
    let sec = project.start_section;
    let master = project.graph.master_bus_id().unwrap();
    // Drive Master gain hot (`1.6`) so loud saw chord intentionally trips Master clip latch.
    if let Some(NodeBody::Bus(mb)) = project.graph.node_mut(master).map(|n| &mut n.body) {
        mb.gain = 1.6;
    }

    let synth_bus = project
        .graph
        .insert_node("Synth Bus", NodeBody::Bus(BusSpec::group()))
        .unwrap();
    let hall_ret = project
        .graph
        .insert_node("Hall Return", NodeBody::Bus(BusSpec::aux_return()))
        .unwrap();
    let hall_rvb = project
        .graph
        .insert_node(
            "Hall Reverb",
            NodeBody::Reverb(ReverbPatch {
                mix: 1.0,
                decay_seconds: 1.2,
                ..ReverbPatch::default()
            }),
        )
        .unwrap();

    let vco = project
        .graph
        .insert_node(
            "Hot VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                level: 1.0,
                ..VcoModule::default()
            }),
        )
        .unwrap();
    let env = project
        .graph
        .insert_node(
            "Env",
            NodeBody::Env(EnvModule {
                attack_ms: 2.0,
                decay_ms: 80.0,
                sustain: 1.0,
                release_ms: 60.0,
                ..EnvModule::default()
            }),
        )
        .unwrap();
    let vca = project
        .graph
        .insert_node("VCA", NodeBody::Vca(VcaModule::default()))
        .unwrap();
    let pat = project
        .graph
        .insert_node(
            "Long Note",
            NodeBody::Notes(NotesSpec {
                length_bars: 1,
                events: vec![NoteSpan::at_step(0, PitchSpec::Midi(60))
                    .with_gate_steps(16.0)
                    .with_velocity(1.0)],
                ..NotesSpec::default()
            }),
        )
        .unwrap();

    project
        .graph
        .connect_wire(
            (sec, OutPort::Activate),
            (pat, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (pat, OutPort::Out),
            (vco, InPort::Events),
            WirePayload::events_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (vco, OutPort::Out),
            (vca, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (env, OutPort::Out),
            (vca, InPort::Cv),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (vca, OutPort::Out),
            (synth_bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (synth_bus, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (synth_bus, OutPort::Out),
            (hall_ret, InPort::AudioIn),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.75,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (hall_ret, OutPort::Out),
            (hall_rvb, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    project
        .graph
        .connect_wire(
            (hall_rvb, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();

    let plan = cadence_core::eval::compile_execution_plan(&project, sr).unwrap();
    let return_ch = plan
        .stream_ops
        .iter()
        .find_map(|op| match op {
            cadence_core::eval::StreamOp::BusMix {
                node_id, channel, ..
            } if *node_id == hall_ret => Some(*channel),
            _ => None,
        })
        .expect("Hall Return channel");

    let shared = Shared::new_arc();
    let mut engine = Engine::new(plan.score, Vec::new(), sr, Arc::clone(&shared));
    let mut block = [[0.0_f32; 2]; 64];

    // 1. Start playback and render ~0.20 s (50 * 64 = 3200 frames) to excite reverb & clip Master.
    assert!(shared.push_transport(TransportIntent::Play { playing: true }));
    engine.poll_controls();
    for _ in 0..50 {
        engine.render_block(&mut block);
    }

    let read_meter = |ch: ChannelRef| {
        shared
            .ctrl
            .mixer_meters
            .iter()
            .filter_map(super::shared::SharedChannelMeter::read)
            .find(|m| m.channel == ch)
            .expect("channel meter")
    };
    let master_playing = read_meter(ChannelRef::Master);
    let ret_playing = read_meter(return_ch);
    assert!(
        master_playing.clipped,
        "Master must latch clipped when driven above 0 dBFS: {master_playing:?}"
    );
    assert!(
        ret_playing.output_peak[0].max(ret_playing.output_peak[1]) > 0.02,
        "Hall Return must have active reverb energy before Stop: {ret_playing:?}"
    );

    // 2. Stop transport (`Play { playing: false }`): sequencer voice releases naturally while
    //    reverb tail continues metering truthfully right after Stop (zero fake snapping!).
    assert!(shared.push_transport(TransportIntent::Play { playing: false }));
    engine.poll_controls();
    for _ in 0..25 {
        engine.render_block(&mut block);
    }
    let ret_early_tail = read_meter(return_ch);
    assert!(
        ret_early_tail.output_peak[0].max(ret_early_tail.output_peak[1]) > 0.005,
        "Reverb tail must remain honestly audible & metered immediately after Stop: {ret_early_tail:?}"
    );

    // 3. Keep running blocks while stopped (~6 seconds at 16 kHz = 1500 * 64 frames):
    //    all ballistic meters and peak holds decay truthfully to exact 0.0 (-inf dBFS),
    //    while `clipped` STAYS LATCHED until explicit `clear_clips`!
    for _ in 0..1_500 {
        engine.render_block(&mut block);
    }
    let master_decayed = read_meter(ChannelRef::Master);
    let ret_decayed = read_meter(return_ch);
    assert_eq!(
        master_decayed.output_peak, [0.0, 0.0],
        "Master ballistic meter must decay truthfully to 0.0 after reverb tail drains: {master_decayed:?}"
    );
    assert_eq!(
        ret_decayed.output_peak, [0.0, 0.0],
        "Return ballistic meter must decay truthfully to 0.0 after reverb tail drains: {ret_decayed:?}"
    );
    assert!(
        master_decayed.clipped,
        "Master clipped latch must remain true after Stop decay until clear_clips(): {master_decayed:?}"
    );

    // 4. Explicit `clear_clips` clears the latched clip & hot flags immediately!
    shared.ctrl.clear_clips.store(true, Ordering::Release);
    engine.poll_controls();
    let master_cleared = read_meter(ChannelRef::Master);
    assert!(
        !master_cleared.clipped && !master_cleared.hot,
        "clear_clips must clear latched clipped and hot flags: {master_cleared:?}"
    );
}

#[test]
fn packed_channel_kind_packed_rt_event_and_input_error_code_roundtrip_cleanly() {
    use super::shared::{AudioInputErrorCode, PackedChannelKind, PackedRtEvent, EVENT_HAS_BINDING};

    assert_eq!(PackedChannelKind::decode_ref(0, 99), None);
    for ch in [ChannelRef::Master, ChannelRef::Channel(42)] {
        let (raw, id) = PackedChannelKind::encode_ref(ch);
        assert_eq!(PackedChannelKind::decode_ref(raw, id), Some(ch));
    }

    let events = [
        PackedRtEvent::LiveNoteOn {
            track_index: 3,
            midi: 64,
            velocity: 1.0,
            sustain: true,
        },
        PackedRtEvent::LiveNoteOn {
            track_index: 7,
            midi: 36,
            velocity: 0.0,
            sustain: false,
        },
        PackedRtEvent::LiveNoteOff {
            track_index: 3,
            midi: 64,
        },
        PackedRtEvent::Transport(TransportIntent::Play { playing: true }),
        PackedRtEvent::Transport(TransportIntent::Seek { step: 128 }),
        PackedRtEvent::Transport(TransportIntent::Reset { step: 0 }),
        PackedRtEvent::AuditionSlot,
    ];
    for ev in events {
        let bits = ev.encode();
        assert_eq!(PackedRtEvent::decode(bits), Some(ev));
        assert_eq!(PackedRtEvent::decode(bits | EVENT_HAS_BINDING), Some(ev));
        assert_eq!(
            PackedRtEvent::is_transport_bits(bits),
            matches!(ev, PackedRtEvent::Transport(_))
        );
    }

    assert_eq!(AudioInputErrorCode::from_u8(0).message(), None);
    assert!(AudioInputErrorCode::from_u8(1).message().is_some());
    assert!(AudioInputErrorCode::from_u8(2).message().is_some());
}
