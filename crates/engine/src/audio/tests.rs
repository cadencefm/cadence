use super::*;
use crate::audio::engine::Engine;
use crate::audio::shared::{KeyAction, ProjectPublication, Shared};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::dsp::{resample_stereo, EnvMode};
use cadence_core::material::{
    Lane, LiveFlags, LiveSegment, Modulation, Node, NodeBody, Placement, Project, TransformOp,
    ValuePoint, ValueUnit,
};
use cadence_core::mixer::{EffectDevice, OutParam, Rack, RackRef, RackSend, MAX_EFFECT_DEVICES};
use cadence_core::music::{ChordTone, EndRule, NoteEvent};
use cadence_core::params::{ParamRef, RackParam, ValueMode, ZoneParam};
use cadence_core::rack::{
    drum_midi, module_sample_key, EnvModule, FilterMode, FilterModule, InPort, ModuleKind,
    ModuleParam, NoiseColor, NoiseModule, OutModule, PanelPin, PatchCable, PitchTracking,
    RackModule, RackPatch, RackZone, SamplerModule, TriggerMode, VcaModule, VcoModule, VoiceMode,
    VoiceSettings, Waveform,
};
use cadence_core::sampler::{SampleData, SampleLoopMode, SampleMetadata};
use cadence_core::score::LiveWindow;
use cadence_core::store::Destination;
use cadence_core::timeline::Segment;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A 16-bit file with nothing added to it, so tests can compare exact levels.
fn plain_wav(destination: &Destination, sample_rate: u32) -> WavOutput<'_> {
    WavOutput {
        destination,
        format: cadence_core::wav::WavFormat::Pcm16 { dither: false },
        sample_rate,
    }
}

fn note(step: u32, degree: i16) -> NoteEvent {
    NoteEvent::degree(step, degree)
        .with_velocity(Velocity::new(0.85).unwrap())
        .with_gate(NoteGate::new(0.5).unwrap())
}

fn all_notes(len: u32, degree: i16) -> Vec<NoteEvent> {
    (0..len).map(|step| note(step, degree)).collect()
}

fn rack_project(length_steps: u32, events: Vec<NoteEvent>, rack: RackPatch) -> Project {
    let mut p = Project::empty();
    p.bpm = cadence_core::domain::Bpm::DEFAULT;
    p.bars = cadence_core::domain::BarCount::new(2).unwrap();
    p.end = EndRule::Loop;
    p.master.out.gain = 1.0;
    p.nodes.push(Node::named(
        1,
        "Notes",
        NodeBody::Notes {
            length_steps,
            events,
        },
    ));
    p.racks.push(Rack::voice(1, "Lead", rack));
    let mut lane = Lane::new(1, "Lead", 1);
    lane.placements.push(Placement::new(1, 1, 0, 32));
    p.lanes.push(lane);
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
fn float_import_recovers_the_original_transient_with_rack_trim() {
    let mut rack = RackPatch::default_sampler();
    rack.panel_pins.clear();
    rack.zones = vec![RackZone::blank_sample(1, "Hit")];
    sampler_mut(&mut rack).path = Some("./hit.wav".into());
    let hit = NoteEvent::midi(0, 60).with_velocity(Velocity::new(1.0).unwrap());
    let mut project = rack_project(16, vec![hit], rack);
    let unity = project.compile().unwrap();
    project.racks[0].out.gain = 0.25;
    let trimmed = project.compile().unwrap();
    project.racks[0].out.gain = 1.0;
    sampler_mut(project.racks[0].voice_patch_mut().unwrap()).level = 0.25;
    let source_trimmed = project.compile().unwrap();

    for channels in [1, 2] {
        let bank = |scale: f32| {
            let mut wav = std::io::Cursor::new(Vec::new());
            let spec = hound::WavSpec {
                channels,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            };
            let mut writer = hound::WavWriter::new(&mut wav, spec).unwrap();
            for i in 0..256 {
                let sample = [2.5, -2.0, 1.25, -0.5].get(i).copied().unwrap_or(0.0) * scale;
                writer.write_sample(sample).unwrap();
                if channels == 2 {
                    writer.write_sample(-sample * 0.75).unwrap();
                }
            }
            writer.finalize().unwrap();
            let audio = cadence_core::sampler::decode_sample_bytes(
                wav.get_ref(),
                "hit".into(),
                "./hit.wav".into(),
                "hit.wav".into(),
            )
            .unwrap();
            vec![(module_sample_key(1, 1, 1), audio)]
        };
        let (report, actual) =
            render_schedule_f32(&[(0, &trimmed)], 0, 1, bank(1.0), 48_000).unwrap();
        let (_, reference) = render_schedule_f32(&[(0, &unity)], 0, 1, bank(0.25), 48_000).unwrap();
        assert!(actual[0][0] > 0.4 && actual[1][0] < -0.3);
        let (_, recovered) =
            render_schedule_f32(&[(0, &source_trimmed)], 0, 1, bank(1.0), 48_000).unwrap();
        assert_eq!(actual.len(), reference.len());
        assert_eq!(recovered.len(), reference.len());
        for (frame, (a, b)) in actual.iter().zip(&reference).enumerate() {
            // Source trim precedes the voice, so every sample must null exactly.
            assert_eq!(&recovered[frame], b, "{channels} channels, frame {frame}");
            // Rack trim follows the voice. Its DC tail can retire at a different
            // frame, but any residual must be below half a signed 16-bit step.
            for (&x, &y) in a.iter().zip(b) {
                if y != 0.0 {
                    assert_eq!(x, y);
                } else {
                    assert!(x.abs() < 0.5 / f32::from(i16::MAX));
                }
            }
        }
        assert!(report
            .racks
            .iter()
            .any(|r| r.rack == RackRef::Rack(1) && r.hot));
        assert!(report.racks.iter().all(|r| !r.clipped && !r.non_finite));
        assert_eq!(report.output.full_scale_samples, 0);

        let (loud, pcm) = render_schedule_pcm(&[(0, &unity)], 0, 1, bank(1.0), 48_000).unwrap();
        assert!(loud
            .racks
            .iter()
            .any(|r| r.rack == RackRef::Master && r.clipped));
        assert_eq!([pcm[0][0], pcm[1][0]], [i16::MAX, -i16::MAX]);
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
    let destination = Destination::unused(&wav);
    render_wav_with_samples(&fx.score, fx.samples, plain_wav(&destination, 24_000), 1).unwrap();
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
    let hit = |midi, offset| {
        NoteEvent::midi(0, midi)
            .with_offset(offset)
            .with_velocity(Velocity::new(0.9).unwrap())
            .with_gate(NoteGate::new(0.2).unwrap())
    };
    let score = rack_project(16, vec![hit(60, 0.0), hit(72, 0.5)], rack)
        .compile()
        .unwrap();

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
    let rack_id = score.racks[0].id();
    assert!(rt.live_note_on_rack(rack_id, 64, 0.9, true, None));
    wait_until(|| rt.snapshot().peak > 0.02);
    assert!(rt.live_note_off_rack(rack_id, 64));

    // Audition preview_rack & preview_sample work cleanly while stopped!
    rt.preview_rack(RackPatch::acid_303(), vec![], 48, 0.95)
        .unwrap();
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
            pitch: cadence_core::music::Pitch::Degree {
                degree: 3,
                accidental: 0,
            },
            velocity: Velocity::new(0.7).unwrap(),
            gate: NoteGate::new(0.5).unwrap(),
        },
        ChordTone {
            pitch: cadence_core::music::Pitch::Degree {
                degree: 5,
                accidental: 0,
            },
            velocity: Velocity::new(0.7).unwrap(),
            gate: NoteGate::new(0.5).unwrap(),
        },
    ]);
    let mut p = rack_project(4, vec![chord_step], RackPatch::default_synth());
    let mut ret = Rack::return_rack(2, "Echo");
    ret.chain.push(EffectDevice::delay(1));
    p.racks.push(ret);
    p.racks[0].out.sends.push(RackSend {
        target: 2,
        amount: 0.0,
    });
    // Automate Rack 1 -> Echo return send via first-class ParamRef::Send!
    p.nodes.push(Node::named(
        2,
        "Echo Send",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.65,
                },
                ValuePoint {
                    step: 8,
                    value: 0.0,
                },
            ],
        },
    ));
    p.modulations.push(Modulation {
        id: 1,
        name: "Lead Echo Send".into(),
        target: ParamRef::Send {
            rack: RackRef::Rack(1),
            target: 2,
        },
        node: 2,
    });

    let score = p.compile().unwrap();
    let report = render_measure_report(&score, Vec::new(), 1, 24_000).unwrap();
    assert!(report.output.peak[0] > 0.05);
    assert!(
        report
            .racks
            .iter()
            .any(|c| c.rack == RackRef::Rack(2) && c.output_peak_hold[0] > 0.01),
        "return delay must receive modulated Rack.out.sends audio"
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
    shared.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score, Vec::new(), 16_000, Arc::clone(&shared));
    // 4 steps at 120 BPM @ 16 kHz = 8000 frames; run 10000 frames.
    for _ in 0..10_000 {
        engine.next_frame();
    }
    assert!(
        !shared.playing.load(Ordering::Acquire),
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

#[test]
fn mono_live_reattack_moves_between_layers_and_restores_other_held_keys() {
    use super::voice_pool::{LiveNote, VoicePool, ZoneTriggerCtx};
    let mut rack = RackPatch::default_synth();
    let soft = &mut rack.zones[0];
    soft.voice.voice_mode = VoiceMode::Mono;
    soft.voice.legato = true;
    soft.high_vel = 0.5;
    let soft_id = soft.id;
    let mut hard = soft.clone();
    hard.id = soft_id + 1;
    hard.name = "Hard".into();
    hard.low_vel = 0.5;
    hard.high_vel = 1.0;
    let hard_id = hard.id;
    rack.zones.push(hard);
    let score = rack_project(4, vec![], rack.clone()).compile().unwrap();
    let samples = Vec::new();
    let ctx = ZoneTriggerCtx {
        project: &score,
        samples: &samples,
        sample_rate: 48_000.0,
        bpm: score.bpm,
        rendered_frames: 0,
        position: 0.,
    };
    let mut pool = VoicePool::new(ctx.sample_rate);
    let press = |midi, velocity| LiveNote {
        track_idx: 0,
        track_id: 1,
        midi,
        velocity,
    };
    let held = |pool: &VoicePool| {
        let mut keys = pool
            .voices()
            .iter()
            .filter(|v| v.active && !v.is_releasing())
            .filter_map(|v| v.live_key.map(|key| (v.zone_id, key)))
            .collect::<Vec<_>>();
        keys.sort_unstable();
        keys
    };
    pool.handle_live_note_on(&ctx, press(60, 0.4), 1);
    assert_eq!(held(&pool), [(soft_id, 60)]);
    let envelope = |pool: &VoicePool| {
        pool.voices()
            .iter()
            .find(|v| v.live_key == Some(60))
            .unwrap()
            .modular
            .env_stage_and_level(4)
            .unwrap()
    };
    for _ in 0..64 {
        pool.render_frame(&samples, None);
    }
    let before = envelope(&pool);
    assert!(before.1 > 0.);
    pool.handle_live_note_on(&ctx, press(60, 0.4), 2);
    assert_eq!(envelope(&pool), before, "same-zone reattack keeps legato");
    pool.handle_live_note_on(&ctx, press(60, 0.9), 3);
    assert_eq!(held(&pool), [(hard_id, 60)]);
    pool.handle_live_note_off(&ctx, press(60, 0.0), &mut 3);
    assert!(held(&pool).is_empty());

    // Excitation trim must not move a held note across the velocity split.
    pool.handle_live_note_on(&ctx, press(62, 0.52), 4);
    assert_eq!(held(&pool), [(hard_id, 62)]);
    pool.handle_live_note_off(&ctx, press(62, 0.), &mut 4);

    // A key below the split returns to the soft layer after reattack.
    pool.handle_live_note_on(&ctx, press(62, 0.49), 4);
    pool.handle_live_note_on(&ctx, press(60, 0.4), 5);
    assert_eq!(held(&pool), [(soft_id, 60)]);
    pool.handle_live_note_on(&ctx, press(60, 0.9), 6);
    assert_eq!(held(&pool), [(soft_id, 62), (hard_id, 60)]);
    pool.handle_live_note_off(&ctx, press(60, 0.0), &mut 7);
    assert_eq!(held(&pool), [(soft_id, 62)]);

    // An edit can exclude the pitch from all zones before its next attack.
    rack.zones[0].high_midi = 61;
    rack.zones[0].root_midi = 60;
    let edited = rack_project(4, vec![], rack).compile().unwrap();
    let ctx = ZoneTriggerCtx {
        project: &edited,
        ..ctx
    };
    pool.handle_live_note_on(&ctx, press(62, 0.4), 8);
    assert!(held(&pool).is_empty());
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
        muted: false,
        solo: false,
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
        muted: false,
        solo: false,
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
        muted: false,
        solo: false,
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
fn acid_303_accent_and_percussion_rack_with_hat_choke_render_cleanly() {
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
        let s = note(0, 1).with_velocity(Velocity::new(vel).unwrap());
        let p = rack_project(4, vec![s], acid.clone());
        let score = p.compile().unwrap();
        let report = render_measure_report(&score, Vec::new(), 1, 24_000).unwrap();
        report.output.peak[0]
    };
    let soft = render_single(0.45);
    let accent = render_single(0.98);
    assert!(
        accent > soft * 1.8,
        "Acid accented hit ({accent}) should punch noticeably harder than soft ({soft})"
    );

    // 2. Verify multi-zone drumkit Rack renders drums AND closed hat actually chokes open hat.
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
        panel_pins: Vec::new(),
    };
    kit.validate().unwrap();

    let build_kit_project = |events: Vec<NoteEvent>| -> Project {
        let mut project = Project::empty();
        project.bpm = cadence_core::domain::Bpm::new(128.0).unwrap();
        project.bars = cadence_core::domain::BarCount::new(1).unwrap();
        project.root_midi = drum_midi::BD; // C2 = 36
        project.scale = (0..12).collect(); // chromatic so degrees map directly to kit pads
        project.racks.push(Rack::voice(1, "Test Kit", kit.clone()));
        project.nodes.push(Node::named(
            1,
            "Beat",
            NodeBody::Notes {
                length_steps: 16,
                events,
            },
        ));
        let mut lane = Lane::new(1, "Drums", 1);
        lane.placements.push(Placement::new(1, 1, 0, 16));
        project.lanes.push(lane);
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
    let report = render_measure_report(&score, Vec::new(), 1, 24_000).unwrap();
    assert!(
        report.output.peak[0] > 0.15,
        "Multi-zone kit Rack must render audible punch (peak={})",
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
fn per_channel_stem_export_writes_master_and_isolated_audio_stems() {
    let dir1 = tempfile::tempdir().unwrap();
    let dir2 = tempfile::tempdir().unwrap();
    let fx = crate::test_fixtures::kitchen_sink_fixture(24_000);
    let flags = cadence_core::mixer::LiveFlags::default();
    let expected_voice_racks = fx.project.voice_racks().count();
    let dithered = cadence_core::wav::WavFormat::Pcm16 { dither: true };
    let summary1 = render_stems_with_samples_report(
        &fx.project,
        &flags,
        fx.samples.clone(),
        WavOutput {
            format: dithered,
            ..plain_wav(&Destination::unused(dir1.path()), 24_000)
        },
        0,
        16,
    )
    .unwrap();
    let summary2 = render_stems_with_samples_report(
        &fx.project,
        &flags,
        fx.samples,
        WavOutput {
            format: dithered,
            ..plain_wav(&Destination::unused(dir2.path()), 24_000)
        },
        0,
        16,
    )
    .unwrap();

    assert!(summary1.master.path.is_file());
    assert_eq!(summary1.stems.len(), expected_voice_racks);
    assert_eq!(summary1.master.report, summary2.master.report);
    assert_eq!(
        std::fs::read(&summary1.master.path).unwrap(),
        std::fs::read(&summary2.master.path).unwrap(),
        "parallel stem export Master WAV must be bit-identical across runs"
    );
    for (idx, (stem1, stem2)) in summary1
        .stems
        .iter()
        .zip(summary2.stems.iter())
        .map(|(stem1, stem2)| (&stem1.path, &stem2.path))
        .enumerate()
    {
        assert!(stem1.is_file(), "Missing stem {}", stem1.display());
        assert_eq!(stem1.file_name(), stem2.file_name());
        let expected_prefix = format!("{:02}-", idx + 1);
        assert!(
            stem1
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(&expected_prefix),
            "stem {idx} filename order mismatch: {}",
            stem1.display()
        );
        let reader = hound::WavReader::open(stem1).unwrap();
        assert_eq!(reader.spec().channels, 2);
        assert_eq!(reader.spec().sample_rate, 24_000);
        assert!(reader.len() > 0);
        assert_eq!(
            std::fs::read(stem1).unwrap(),
            std::fs::read(stem2).unwrap(),
            "parallel stem export {} must be bit-identical across runs",
            stem1.display()
        );
    }
    assert!(summary1.master.report.output.peak[0] > 0.05);
}

#[test]
fn stems_are_dithered_with_separate_noise() {
    let dir = tempfile::tempdir().unwrap();
    let mut song = crate::test_fixtures::kitchen_sink_fixture(24_000);
    song.project.master.out.gain = 0.0;
    let folder = Destination::unused(dir.path());
    let output = WavOutput {
        format: cadence_core::wav::WavFormat::Pcm16 { dither: true },
        ..plain_wav(&folder, 24_000)
    };
    let flags = Default::default();
    let files =
        render_stems_with_samples_report(&song.project, &flags, song.samples, output, 0, 16);
    let files = files.unwrap();
    // Nothing but dither is left in them. The same noise in each would add up in a mix.
    let noise: std::collections::BTreeSet<Vec<u8>> = std::iter::once(&files.master)
        .chain(&files.stems)
        .map(|file| std::fs::read(&file.path).unwrap())
        .collect();
    assert_eq!(noise.len(), 1 + files.stems.len());
}

#[test]
fn an_export_too_long_for_its_depth_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let score = Project::demo().compile().unwrap();
    // Two hours fit in a 16-bit file at this rate, and not in a 32-bit one.
    let steps = 2 * 3_600 * 8;
    let folder = dir.path().join("new");
    let destination = Destination::unused(folder.join("song.wav"));
    let output = WavOutput {
        format: cadence_core::wav::WavFormat::Float32,
        ..plain_wav(&destination, 96_000)
    };
    let error = render_schedule_report(&[(0, &score)], 0, steps, Vec::new(), output).unwrap_err();
    assert!(error.to_string().contains("4 GiB"), "{error:#}");
    assert!(!folder.exists());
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
    let mut p = Project::empty();
    p.bpm = cadence_core::domain::Bpm::DEFAULT;
    p.bars = cadence_core::domain::BarCount::new(1).unwrap();
    p.root_midi = 60;
    p.master.out.gain = 1.0;
    let hit = note(0, 1)
        .with_velocity(Velocity::MAX)
        .with_gate(NoteGate::new(4.0).unwrap());
    p.nodes.push(Node::named(
        1,
        "Hit",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![hit],
        },
    ));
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
        // A 20 ms onset spans four cycles of the sine, then holds at exactly 1.0.
        env.attack_ms = 20.0;
        env.decay_ms = 1.0;
        env.sustain = 1.0;
    }
    out_mut(&mut rack, 5).pan = -1.0; // pan_mono_equal_power(-1.0) = [1.0, 0.0]

    p.racks.push(Rack::voice(1, "RefSmp", rack));
    let mut lane = Lane::new(1, "Ref", 1);
    lane.placements.push(Placement::new(1, 1, 0, 16));
    p.lanes.push(lane);

    let score = p.compile().unwrap();
    let key = module_sample_key(1, 1, 1);
    let report = render_measure_report(&score, vec![(key, sample)], 1, sr).unwrap();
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
        panel_pins: Vec::new(),
    };
    kit.validate().unwrap();

    let mut p = Project::empty();
    p.bpm = cadence_core::domain::Bpm::DEFAULT;
    p.bars = cadence_core::domain::BarCount::new(1).unwrap();
    p.root_midi = 60;
    p.master.out.gain = 1.0;
    p.racks.push(Rack::voice(10, "Kit", kit));
    let hit = note(0, 1)
        .with_velocity(Velocity::MAX)
        .with_gate(NoteGate::new(4.0).unwrap());
    p.nodes.push(Node::named(
        1,
        "Trig",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![hit],
        },
    ));
    let mut lane = Lane::new(1, "Kit", 10);
    lane.placements.push(Placement::new(1, 1, 0, 16));
    p.lanes.push(lane);

    let score = p.compile().unwrap();
    let bank = vec![
        (module_sample_key(10, 1, 1), Arc::clone(&sample)),
        (module_sample_key(10, 2, 1), Arc::clone(&sample)),
    ];
    let shared = Shared::new_arc();
    shared.playing.store(true, Ordering::Release);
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
    edited.racks[0].voice_mut().unwrap().cutoff_hz = 300.0;
    engine.publish_score_update(edited, None);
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
    assert!(shared.push_note(KeyAction::Cue(RackAudition::Note), 10, 42, 1., None));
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
    p.bars = cadence_core::domain::BarCount::new(1).unwrap();
    p.lanes[0].placements[0].length_steps = 16;
    p.end = EndRule::Stop;
    let score = p.compile().unwrap();
    let shared = Shared::new_arc();
    shared.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));
    // 16 steps * 2000 frames = 32000 frames -> stops right at frame 32000.
    for _ in 0..32_005 {
        engine.next_frame();
    }
    assert!(!shared.playing.load(Ordering::Acquire));
    assert_eq!(engine.play_step(), 0);
    // Resume playing -> step 0 fires on the first resumed frame.
    shared.playing.store(true, Ordering::Release);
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
    let hit = |step, midi| {
        NoteEvent::midi(step, midi)
            .with_velocity(Velocity::new(0.9).unwrap())
            .with_gate(NoteGate::new(1.0).unwrap())
    };
    let s_order = rack_project(16, vec![hit(0, 48).with_offset(0.9999), hit(1, 72)], mono)
        .compile()
        .unwrap();
    let sh2 = Shared::new_arc();
    sh2.playing.store(true, Ordering::Release);
    let mut eng2 = Engine::new(s_order, Vec::new(), sr, Arc::clone(&sh2));
    // Step 0 at frame 0 queues offset=0.9999 for frame 1999; step 1 downbeat fires at frame 2000.
    for _ in 0..1999 {
        eng2.next_frame();
    }
    assert!(!eng2.voices().iter().any(|v| v.active));
    eng2.next_frame();
    let pickup = eng2.voices().iter().find(|v| v.active).unwrap();
    assert!((pickup.modular.current_note_pitch() - 48.0).abs() < 0.01);
    eng2.next_frame();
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

    // A final Hold rings past the cut without wrapping to the first point.
    let mut tail_rack = RackPatch::default_synth();
    {
        let env = amp_env_mut(&mut tail_rack);
        env.release_ms = 800.0;
        env.sustain = 1.0;
    }
    let mut p_cont = rack_project(16, all_notes(16, 1), tail_rack);
    p_cont.bars = cadence_core::domain::BarCount::new(1).unwrap();
    p_cont.lanes[0].placements[0].length_steps = 16;
    p_cont.end = EndRule::Continue;
    let mut s_cont = p_cont.compile().unwrap();
    crate::test_fixtures::automate(
        &mut s_cont,
        cadence_core::mixer::MixerParamTarget::Out {
            rack: RackRef::Rack(1),
            param: OutParam::Gain,
        },
        ValueMode::Hold,
        0.0,
        15,
        1.0,
    );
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
fn sampler_frame_pins_switch_decoded_windows_on_trigger_without_heap_operations() {
    use crate::modular_voice::ModuleParams;
    use cadence_core::material::{Section, SectionInstance};
    let rate = 24_000;
    let mut rack = RackPatch::default_sampler();
    let sampler = sampler_mut(&mut rack);
    sampler.path = Some("./test.wav".into());
    sampler.sample_start = 120;
    sampler.sample_end = 1_120;
    let mut project = rack_project(4, vec![note(0, 1)], rack);
    project.root_midi = 60;
    let address = |param| ParamRef::Module {
        rack: 1,
        zone: 1,
        module: 1,
        param,
    };
    let mut section = Section::new(1, "Chorus", 4);
    section.values.extend([
        (address(ModuleParam::SampleEnd), 3_371.0),
        (address(ModuleParam::SampleStart), 2_371.0),
        (address(ModuleParam::LoopStart), 2_604.0),
        (address(ModuleParam::LoopEnd), 3_101.0),
    ]);
    project.sections.push(section);
    project.instances.push(SectionInstance::new(1, 1, 4));
    let score = project.compile().unwrap();
    let mut sample = synthetic_sample(4_800, rate, 440.0);
    for amplitude in &mut Arc::get_mut(&mut sample).unwrap().left[2_371..3_371] {
        *amplitude *= 0.25;
    }
    let bank = vec![(module_sample_key(1, 1, 1), sample)];
    let shared = Shared::new_arc();
    shared.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score, bank, rate, shared);
    let mut peaks = [0.0f32; 3];
    let mut windows = [None; 3];
    crate::test_heap::assert_no_heap_operations(|| {
        for hit in 0..3 {
            // Four sixteenth notes at 120 BPM.
            for i in 0..rate / 2 {
                let [left, right] = engine.next_frame();
                peaks[hit] = peaks[hit].max(left.abs()).max(right.abs());
                if i == 128 {
                    windows[hit] = engine
                        .voices()
                        .iter()
                        .find(|v| v.active)
                        .and_then(|v| v.modular.module_target_params(1));
                }
            }
        }
    });
    let Some(ModuleParams::Sampler(base)) = windows[0] else {
        panic!("Missing first trigger")
    };
    let Some(ModuleParams::Sampler(pin)) = windows[1] else {
        panic!("Missing pinned trigger")
    };
    assert_eq!(windows[2], windows[0]);
    assert_eq!((base.sample_start, base.sample_end), (120, 1_120));
    assert_eq!((pin.sample_start, pin.sample_end), (2_371, 3_371));
    assert_eq!((pin.loop_start, pin.loop_end), (2_604, 3_101));
    assert!(
        peaks[0] > 0.01 && (peaks[1] / peaks[0] - 0.25).abs() < 0.03,
        "{peaks:?}"
    );
    assert!((peaks[0] - peaks[2]).abs() < 0.01, "{peaks:?}");
}

/// One rack for each way a source can be shaped, whether it still sounds just after its sources
/// end, and whether it plays on when only the transport's recordings do.
fn racks_with_every_kind_of_source() -> Vec<(&'static str, RackPatch, bool, bool)> {
    use cadence_core::rack::{LfoModule, LfoShape, ResonatorMode, ResonatorModule};
    let rack = |modules: Vec<ModuleKind>, cables: &[(u16, u16, InPort)]| {
        let mut rack = RackPatch::default_sampler();
        rack.panel_pins.clear();
        let modules = (1..).zip(modules);
        rack.zones[0].modules = modules
            .map(|(id, kind)| RackModule::new(id, "Module", kind))
            .collect();
        rack.zones[0].cables = (1..)
            .zip(cables)
            .map(|(id, &(from, to, port))| PatchCable::new(id, from, to, port, 1.0))
            .collect();
        rack
    };
    let sampler = |one_shot| {
        ModuleKind::Sampler(SamplerModule {
            path: Some("./test.wav".into()),
            one_shot,
            ..SamplerModule::default()
        })
    };
    let out = || ModuleKind::Out(OutModule::default());
    let bare = [(1, 2, InPort::In)];
    let through = [(1, 2, InPort::In), (2, 3, InPort::In)];
    let released_over = |release_ms| {
        ModuleKind::Env(EnvModule {
            mode: EnvMode::Adsr,
            sustain: 1.0,
            release_ms,
            ..EnvModule::default()
        })
    };
    let vco = || ModuleKind::Vco(VcoModule::default());
    let beside_an_enveloped_synth = |source| {
        rack(
            vec![
                source,
                vco(),
                ModuleKind::Vca(VcaModule::default()),
                out(),
                released_over(5.0),
            ],
            &[
                (1, 4, InPort::In),
                (2, 3, InPort::In),
                (3, 4, InPort::In),
                (5, 3, InPort::Cv),
            ],
        )
    };
    let resonator = ModuleKind::Resonator(ResonatorModule {
        mode: ResonatorMode::String,
        decay_ms: 900.0,
        mix: 1.0,
        ..ResonatorModule::default()
    });

    vec![
        (
            "one-shot",
            rack(vec![sampler(true), out()], &bare),
            false,
            false,
        ),
        (
            "gated sample",
            rack(vec![sampler(false), out()], &bare),
            false,
            false,
        ),
        (
            "retriggered one-shot",
            rack(
                vec![sampler(true), out(), ModuleKind::Lfo(LfoModule::default())],
                &[(1, 2, InPort::In), (3, 1, InPort::TrigIn)],
            ),
            false,
            false,
        ),
        (
            "sample under an envelope that retriggers itself",
            rack(
                vec![
                    sampler(false),
                    ModuleKind::Vca(VcaModule::default()),
                    out(),
                    released_over(180.0),
                    ModuleKind::Lfo(LfoModule {
                        shape: LfoShape::Square,
                        rate_hz: 8.0,
                        ..LfoModule::default()
                    }),
                ],
                &[
                    (1, 2, InPort::In),
                    (2, 3, InPort::In),
                    (4, 2, InPort::Cv),
                    (5, 4, InPort::TrigIn),
                ],
            ),
            true,
            false,
        ),
        (
            "one-shot into a resonator",
            rack(vec![sampler(true), resonator.clone(), out()], &through),
            true,
            false,
        ),
        (
            "one-shot under a one-shot envelope",
            rack(
                vec![
                    sampler(true),
                    ModuleKind::Vca(VcaModule::default()),
                    out(),
                    ModuleKind::Env(EnvModule {
                        decay_ms: 8_000.0,
                        trigger_mode: TriggerMode::OneShot,
                        ..EnvModule::default()
                    }),
                ],
                &[(1, 2, InPort::In), (2, 3, InPort::In), (4, 2, InPort::Cv)],
            ),
            false,
            false,
        ),
        (
            "sample with a release",
            rack(
                vec![
                    sampler(true),
                    ModuleKind::Vca(VcaModule::default()),
                    out(),
                    released_over(900.0),
                ],
                &[(1, 2, InPort::In), (2, 3, InPort::In), (4, 2, InPort::Cv)],
            ),
            true,
            false,
        ),
        ("synth", RackPatch::default_synth(), true, true),
        (
            "bare sample beside an enveloped synth",
            beside_an_enveloped_synth(sampler(true)),
            false,
            false,
        ),
        (
            "bare sample beside a long release that shapes nothing",
            rack(
                vec![
                    sampler(true),
                    ModuleKind::Vca(VcaModule::default()),
                    out(),
                    released_over(900.0),
                ],
                &[(1, 3, InPort::In), (2, 3, InPort::In), (4, 2, InPort::Cv)],
            ),
            false,
            false,
        ),
        (
            "bare oscillator beside an enveloped synth",
            beside_an_enveloped_synth(vco()),
            false,
            true,
        ),
        (
            "sample through a VCA its envelope never closes",
            rack(
                vec![
                    sampler(true),
                    ModuleKind::Vca(VcaModule {
                        bias: 0.5,
                        ..VcaModule::default()
                    }),
                    out(),
                    released_over(5.0),
                ],
                &[(1, 2, InPort::In), (2, 3, InPort::In), (4, 2, InPort::Cv)],
            ),
            false,
            false,
        ),
        (
            "synth with tremolo and a release",
            rack(
                vec![
                    vco(),
                    ModuleKind::Vca(VcaModule::default()),
                    out(),
                    released_over(900.0),
                    ModuleKind::Lfo(LfoModule {
                        rate_hz: 20.0,
                        ..LfoModule::default()
                    }),
                ],
                &[
                    (1, 2, InPort::In),
                    (2, 3, InPort::In),
                    (4, 2, InPort::Cv),
                    (5, 2, InPort::Cv),
                ],
            ),
            true,
            true,
        ),
        (
            "bare oscillator into a resonator",
            rack(vec![vco(), resonator, out()], &through),
            true,
            true,
        ),
    ]
}

/// Time for a voice's own DC filter to settle once its sources are silent.
const SETTLE_MS: u32 = 50;

struct SourceStage {
    engine: Engine,
    shared: Arc<Shared>,
    rate: u32,
}

impl SourceStage {
    /// A song holding one long note on `rack`, whose samples are 20 s of a 220 Hz tone.
    fn new(name: &str, rack: RackPatch) -> Self {
        let score = Self::song(rack, 4, 0, 64.0)
            .compile()
            .unwrap_or_else(|e| panic!("{name}: {e:#}"));
        Self::at(score, 0, 20.0)
    }

    /// `bars` bars with one note, at `step` and `gate` steps long.
    fn song(rack: RackPatch, bars: u32, step: u32, gate: f32) -> Project {
        let mut hit = note(step, 1);
        hit.gate = NoteGate::new(gate).unwrap();
        let mut project = rack_project(64, vec![hit], rack);
        project.bars = cadence_core::domain::BarCount::new(bars as usize).unwrap();
        project.lanes[0].placements[0].length_steps = bars * 16;
        project.root_midi = 60;
        project
    }

    /// Ready to play `score` from `step`, with samples that last `seconds`.
    fn at(score: ScoreWindow, step: u64, seconds: f64) -> Self {
        let rate = 24_000;
        let frames = (seconds * f64::from(rate)) as usize;
        let sample = synthetic_sample(frames, rate, 220.0);
        let bank = vec![(module_sample_key(1, 1, 1), sample)];
        let shared = Shared::new_arc();
        let engine = Engine::new_at_step(score, bank, rate, step, Arc::clone(&shared));
        Self {
            engine,
            shared,
            rate,
        }
    }

    fn peak_within(&mut self, ms: u32) -> f32 {
        (0..ms * self.rate / 1_000).fold(0.0_f32, |peak, _| {
            let [l, r] = self.engine.next_frame();
            peak.max(l.abs()).max(r.abs())
        })
    }

    fn heard_within(&mut self, ms: u32) -> bool {
        self.peak_within(ms) > 0.003
    }

    fn next_step(&self) -> u64 {
        self.shared.output.next_step.load(Ordering::Acquire)
    }

    fn send(&mut self, intent: TransportIntent) {
        assert!(self.shared.push_transport(intent));
        crate::test_heap::assert_no_heap_operations(|| self.engine.poll_controls());
    }

    fn publish(&mut self, score: ScoreWindow) {
        self.shared.project_slot.publish(ProjectPublication {
            prepared_effects: self.shared.prepare_effects(&score, false),
            project: Some(Box::new(score)),
            samples: None,
            retired_effects: Vec::with_capacity(MAX_EFFECT_DEVICES),
            generation: self.shared.input_generation.load(Ordering::Acquire),
        });
    }

    fn key(&mut self, action: KeyAction, midi: u8) {
        assert!(self.shared.push_note(action, 1, midi, 0.9, None));
        self.engine.poll_controls();
    }
}

#[test]
fn stopping_the_transport_stops_its_samples_and_lets_tails_ring() {
    for (name, rack, rings, plays_on) in racks_with_every_kind_of_source() {
        let mut stage = SourceStage::new(name, rack);
        stage.send(TransportIntent::Play { playing: true });
        assert!(stage.heard_within(300), "{name} never sounded");
        stage.send(TransportIntent::Play { playing: false });
        stage.heard_within(SETTLE_MS);
        let sounds = rings || plays_on;
        assert_eq!(stage.heard_within(60), sounds, "{name} just after Stop");
        stage.heard_within(2_500);
        assert_eq!(stage.heard_within(100), plays_on, "{name} long after Stop");

        // Notes played by hand don't depend on the transport.
        stage.key(KeyAction::Press, 60);
        assert!(stage.heard_within(200), "{name} ignored a key");
        stage.send(TransportIntent::Play { playing: false });
        stage.heard_within(2_500);
        assert!(stage.heard_within(100), "{name} lost a held key");
    }
}

/// The live score of `song` as `timeline` leads through it, from transport step `base`.
fn score_along(song: &Project, base: u64, timeline: &[Segment]) -> ScoreWindow {
    let flags = LiveFlags::default();
    let segments: Vec<_> = timeline
        .iter()
        .map(|&segment| LiveSegment {
            from: segment.from,
            song,
            flags: &flags,
            active: &[],
            timeline: Some(segment),
            audition: None,
            live_values: &[],
        })
        .collect();
    song.compile_live_window(&flags, base, 8, &segments)
        .unwrap()
}

/// A jump that lands at transport step `at`, on song step `to`, from a passage of `leaves` steps.
fn jump(at: u64, to: u64, leaves: u64) -> Segment {
    Segment {
        leaves: Some(leaves),
        ..Segment::new(at, to, None, EndRule::Loop)
    }
}

#[test]
fn the_song_ends_long_samples_wherever_it_leaves_its_place() {
    use EndRule::{Continue, Loop, Stop};
    // The note starts at step 28, half a second before the song leaves step 32, and sounds for
    // longer than the four seconds of a pass.
    let cases = [
        (
            "stops at its end",
            2,
            vec![Segment::new(0, 0, None, Stop)],
            true,
        ),
        ("loops", 2, vec![Segment::new(0, 0, None, Loop)], true),
        (
            "loops a section",
            4,
            vec![Segment::new(0, 0, Some((0, 32)), Stop)],
            true,
        ),
        (
            "is played from elsewhere",
            4,
            vec![
                Segment::new(0, 0, None, Loop),
                Segment::new(32, 2, None, Loop),
            ],
            true,
        ),
        (
            "jumps to another section",
            4,
            vec![Segment::new(0, 0, None, Loop), jump(32, 2, 32)],
            true,
        ),
        (
            "runs on past its end",
            2,
            vec![Segment::new(0, 0, None, Continue)],
            false,
        ),
        (
            "gets a loop around the place it is playing",
            2,
            vec![
                Segment::new(0, 0, None, Continue),
                Segment::new(30, 30, Some((0, 128)), Continue),
            ],
            false,
        ),
    ];
    for (name, rack, rings, plays_on) in racks_with_every_kind_of_source() {
        for (what, bars, timeline, leaves) in &cases {
            let song = SourceStage::song(rack.clone(), *bars, 28, 64.0);
            let mut stage = SourceStage::at(score_along(&song, 0, timeline), 28, 20.0);
            stage.send(TransportIntent::Play { playing: true });
            assert!(stage.heard_within(500), "{name} never sounded");
            stage.heard_within(SETTLE_MS);
            assert_eq!(
                stage.heard_within(60),
                rings || plays_on || !leaves,
                "{name} just after the song {what}"
            );
            stage.heard_within(2_500);
            assert_eq!(
                stage.heard_within(100),
                plays_on || !leaves,
                "{name} long after the song {what}"
            );
        }
    }
}

/// Hits that are over within a four-second pass, however long their recordings are, with the length
/// of the recording in seconds and of the note in steps.
fn hits_over_within_a_pass() -> Vec<(&'static str, RackPatch, f64, f32)> {
    let sampler = |one_shot, root_midi| {
        ModuleKind::Sampler(SamplerModule {
            path: Some("./test.wav".into()),
            one_shot,
            root_midi,
            ..SamplerModule::default()
        })
    };
    let bare = |sampler| {
        let mut rack = RackPatch::default_kit();
        let zone = &mut rack.zones[0];
        zone.voice.pitch_tracking = PitchTracking::Chromatic;
        zone.modules = vec![
            RackModule::new(1, "Sampler", sampler),
            RackModule::new(2, "Out", ModuleKind::Out(OutModule::default())),
        ];
        zone.cables = vec![PatchCable::new(1, 1, 2, InPort::In, 1.0)];
        rack
    };
    let shaped = |sampler, env: EnvModule| {
        let mut rack = bare(sampler);
        let zone = &mut rack.zones[0];
        zone.modules.push(RackModule::new(
            3,
            "Vca",
            ModuleKind::Vca(VcaModule::default()),
        ));
        zone.modules
            .push(RackModule::new(4, "Env", ModuleKind::Env(env)));
        zone.cables = vec![
            PatchCable::new(1, 1, 3, InPort::In, 1.0),
            PatchCable::new(2, 3, 2, InPort::In, 1.0),
            PatchCable::new(3, 4, 3, InPort::Cv, 1.0),
        ];
        rack
    };
    let short_decay = |mode| EnvModule {
        mode,
        decay_ms: 400.0,
        trigger_mode: TriggerMode::OneShot,
        ..EnvModule::default()
    };
    let clap = EnvModule {
        delay_ms: 60.0,
        bursts: 4,
        burst_spacing_ms: 30.0,
        ..short_decay(EnvMode::HoldDecay)
    };
    let gated = EnvModule {
        mode: EnvMode::Adsr,
        sustain: 1.0,
        release_ms: 300.0,
        ..EnvModule::default()
    };
    vec![
        ("a drum hit", bare(sampler(true, 60)), 0.4, 1.0),
        (
            "a hit almost a pass long",
            bare(sampler(true, 60)),
            3.9,
            1.0,
        ),
        (
            "a long recording an octave up",
            bare(sampler(true, 48)),
            7.0,
            1.0,
        ),
        (
            "a long recording under a short decay",
            shaped(sampler(true, 60), short_decay(EnvMode::Adsr)),
            20.0,
            1.0,
        ),
        (
            "a long recording under a clap envelope",
            shaped(sampler(true, 60), clap),
            20.0,
            1.0,
        ),
        (
            "a short note on a long recording",
            bare(sampler(false, 60)),
            20.0,
            3.0,
        ),
        (
            "a short note under an envelope",
            shaped(sampler(false, 60), gated),
            20.0,
            3.0,
        ),
    ]
}

#[test]
fn loops_and_jumps_let_a_hit_ring_through_exactly_as_if_the_song_ran_on() {
    // The hit is on the last step of two bars. The song leaves them 125 ms later, and the hit is
    // due again 3.875 s after that.
    let play = |rack: &RackPatch, seconds, gate, timeline: &[Segment]| {
        let song = SourceStage::song(rack.clone(), 2, 31, gate);
        let mut stage = SourceStage::at(score_along(&song, 0, timeline), 31, seconds);
        stage.send(TransportIntent::Play { playing: true });
        let before = stage.peak_within(120);
        let after: Vec<_> = (0..stage.rate * 3)
            .map(|_| stage.engine.next_frame())
            .collect();
        (before, after)
    };
    let whole = |end| [Segment::new(0, 0, None, end)];
    let section = [Segment::new(0, 0, Some((0, 32)), EndRule::Stop)];
    let cue = [
        Segment::new(0, 0, None, EndRule::Loop),
        Segment::new(32, 0, None, EndRule::Loop),
    ];
    for (name, rack, seconds, gate) in hits_over_within_a_pass() {
        let (before, runs_on) = play(&rack, seconds, gate, &whole(EndRule::Continue));
        assert!(before > 0.003, "{name} never sounded");
        assert!(
            play(&rack, seconds, gate, &whole(EndRule::Loop)).1 == runs_on,
            "{name} was cut by the song's loop"
        );
        assert!(
            play(&rack, seconds, gate, &section).1 == runs_on,
            "{name} was cut by a section's loop"
        );
        let jumps = [Segment::new(0, 0, None, EndRule::Loop), jump(32, 0, 32)];
        assert!(
            play(&rack, seconds, gate, &jumps).1 == runs_on,
            "{name} was cut by a jump"
        );
        // Going back to the start by hand is neither, however alike the steps look.
        assert!(
            play(&rack, seconds, gate, &cue).1 != runs_on,
            "{name} rang through a cue"
        );
    }

    let (_, rack, ..) = hits_over_within_a_pass().remove(0);
    let peak = |frames: &[[f32; 2]]| {
        frames
            .iter()
            .flatten()
            .fold(0.0_f32, |peak, v| peak.max(v.abs()))
    };
    let settled = 24 * SETTLE_MS as usize;
    // A recording a little longer than the pass would still be sounding when it is due again. One
    // that outlasts the bar a jump leaves would play over what follows, however long the song is.
    let leaves_a_bar = [Segment::new(0, 0, None, EndRule::Loop), jump(32, 0, 16)];
    for (seconds, timeline) in [(4.1, &whole(EndRule::Loop)[..]), (2.1, &leaves_a_bar)] {
        let (_, runs_on) = play(&rack, seconds, 1.0, &whole(EndRule::Continue));
        let (_, leaves) = play(&rack, seconds, 1.0, timeline);
        assert!(peak(&runs_on[settled..]) > 0.003, "{seconds} s");
        assert!(peak(&leaves[settled..]) < 0.003, "{seconds} s");
    }
}

#[test]
fn playing_from_a_new_place_ends_the_songs_samples_and_plays_the_note_it_lands_on() {
    for (name, mut rack, rings, plays_on) in racks_with_every_kind_of_source() {
        // A mono voice could otherwise slide from the note that is ending and stay silent.
        rack.zones[0].voice.voice_mode = VoiceMode::Mono;
        rack.zones[0].voice.legato = true;
        let song = SourceStage::song(rack, 4, 60, 64.0);
        for (to, lands_on_a_note) in [(8, false), (60, true)] {
            let start = Segment::new(0, 0, None, EndRule::Loop);
            let mut stage = SourceStage::at(score_along(&song, 0, &[start]), 60, 20.0);
            stage.send(TransportIntent::Play { playing: true });
            assert!(stage.heard_within(300), "{name} never sounded");
            let now = stage.next_step();
            // Running on past the end keeps the song from leaving its place a second time.
            let cue = Segment::new(now, to, None, EndRule::Continue);
            stage.publish(score_along(&song, now, &[cue]));
            stage.send(TransportIntent::Seek { step: now });
            stage.send(TransportIntent::Play { playing: true });

            stage.heard_within(SETTLE_MS);
            assert_eq!(
                stage.heard_within(60),
                rings || plays_on || lands_on_a_note,
                "{name} just after playing from {to}"
            );
            stage.heard_within(2_500);
            assert_eq!(
                stage.heard_within(100),
                plays_on || lands_on_a_note,
                "{name} long after playing from {to}"
            );
        }
    }
}

#[test]
fn a_loop_leaves_samples_played_by_hand_alone() {
    for (name, rack, ..) in racks_with_every_kind_of_source() {
        let mut song = SourceStage::song(rack, 4, 0, 64.0);
        song.lanes.clear();
        let timeline = [Segment::new(0, 0, None, EndRule::Loop)];
        let mut stage = SourceStage::at(score_along(&song, 0, &timeline), 60, 20.0);
        stage.send(TransportIntent::Play { playing: true });
        stage.key(KeyAction::Press, 60);
        assert!(stage.heard_within(500), "{name} never sounded");
        stage.heard_within(1_000);
        assert!(stage.heard_within(100), "{name} stopped at the loop");
    }
}

#[test]
fn fading_sources_ends_every_note_and_leaves_tails_and_the_song_running() {
    for (name, rack, rings, _) in racks_with_every_kind_of_source() {
        for by_hand in [false, true] {
            let mut stage = SourceStage::new(name, rack.clone());
            if by_hand {
                stage.key(KeyAction::Press, 60);
            } else {
                stage.send(TransportIntent::Play { playing: true });
            }
            assert!(stage.heard_within(300), "{name} never sounded");
            let step = stage.next_step();
            stage.send(TransportIntent::FadeSources { or_rings: false });
            // Letting go of the key afterwards must not cut the tail it left.
            stage.key(KeyAction::Release, 60);
            assert_eq!(stage.next_step(), step, "{name} moved the playhead");
            assert_eq!(stage.shared.playing.load(Ordering::Acquire), !by_hand);
            stage.heard_within(SETTLE_MS);
            assert_eq!(stage.heard_within(60), rings, "{name} just after the fade");
            stage.heard_within(2_500);
            assert!(!stage.heard_within(100), "{name} long after the fade");
            assert_eq!(stage.next_step() > step, !by_hand, "{name} playback");

            stage.key(KeyAction::Press, 62);
            assert!(stage.heard_within(200), "{name} ignored the next key");
        }
    }
}

#[test]
fn a_rack_that_feeds_itself_rings_until_a_second_fade() {
    use cadence_core::rack::{DriveModule, FilterModule, InPort, PatchCable, RackModule};
    // After the amplifier, a filter and a drive feed each other.
    let mut rack = RackPatch::default_synth();
    let zone = &mut rack.zones[0];
    let out = zone.out_module().unwrap().id;
    let (filter, drive) = (40, 41);
    for cable in &mut zone.cables {
        if cable.to_module == out && cable.to_port == InPort::In {
            cable.to_module = filter;
        }
    }
    zone.modules.push(RackModule::new(
        filter,
        "Ring",
        ModuleKind::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: 900.0,
            resonance: 0.6,
            ..FilterModule::default()
        }),
    ));
    zone.modules.push(RackModule::new(
        drive,
        "Feed",
        ModuleKind::Drive(DriveModule {
            drive: 0.4,
            ..DriveModule::default()
        }),
    ));
    zone.cables.extend([
        PatchCable::new(40, filter, drive, InPort::In, 1.0),
        PatchCable::new(41, drive, filter, InPort::In, 2.0),
        PatchCable::new(42, drive, out, InPort::In, 1.0),
    ]);

    let mut stage = SourceStage::new("filter and drive", rack);
    stage.key(KeyAction::Press, 60);
    assert!(stage.heard_within(300));
    // Pausing the song ends the note and leaves the loop alone, however often it is sent.
    for _ in 0..2 {
        stage.send(TransportIntent::FadeSources { or_rings: false });
        stage.heard_within(5_000);
        assert!(stage.heard_within(100), "the loop stopped by itself");
    }
    stage.send(TransportIntent::FadeSources { or_rings: true });
    stage.heard_within(1_000);
    assert!(!stage.heard_within(100), "the loop rings on");

    // With a note held as well, the first fade is for the note.
    stage.key(KeyAction::Press, 62);
    stage.heard_within(300);
    stage.send(TransportIntent::FadeSources { or_rings: true });
    stage.heard_within(1_000);
    assert!(stage.heard_within(100), "the tail was cut with the note");
}

#[test]
fn fading_sources_ends_an_audition_at_once_and_leaves_its_tail() {
    for (name, rack, rings, _) in racks_with_every_kind_of_source() {
        let mut stage = SourceStage::new(name, rack);
        stage.key(KeyAction::Cue(RackAudition::Note), 60);
        assert!(
            (0..30).any(|_| stage.heard_within(10)),
            "{name} never sounded"
        );
        assert!(stage.shared.audition_active(), "{name}");
        stage.send(TransportIntent::FadeSources { or_rings: false });
        assert!(!stage.shared.audition_active(), "{name}");
        stage.heard_within(SETTLE_MS);
        assert_eq!(stage.heard_within(60), rings, "{name} just after the fade");
        stage.heard_within(2_500);
        assert!(!stage.heard_within(100), "{name} long after the fade");
    }
}

#[test]
fn fading_sources_never_brings_back_a_note_that_is_ending() {
    for (name, rack, ..) in racks_with_every_kind_of_source() {
        let peak_after_release = |fade: bool| {
            let mut stage = SourceStage::new(name, rack.clone());
            stage.key(KeyAction::Press, 60);
            assert!(stage.heard_within(300), "{name} never sounded");
            stage.key(KeyAction::Release, 60);
            stage.heard_within(5);
            if fade {
                stage.send(TransportIntent::FadeSources { or_rings: false });
            }
            stage.peak_within(20)
        };
        let (faded, released) = (peak_after_release(true), peak_after_release(false));
        assert!(
            faded <= released * 1.01,
            "{name}: {faded} after the fade, {released} without it"
        );
    }
}

#[test]
fn fading_sources_forgets_held_keys() {
    let mut rack = RackPatch::default_synth();
    rack.zones[0].voice.voice_mode = VoiceMode::Mono;
    let mut stage = SourceStage::new("mono", rack);
    stage.key(KeyAction::Press, 60);
    stage.key(KeyAction::Press, 64);
    assert!(stage.heard_within(200));
    stage.send(TransportIntent::FadeSources { or_rings: false });
    stage.heard_within(2_500);
    // Letting go of the next key would otherwise return to one that was held before the fade.
    stage.key(KeyAction::Press, 67);
    assert!(stage.heard_within(200));
    stage.key(KeyAction::Release, 67);
    stage.heard_within(2_500);
    assert!(!stage.heard_within(200));
}

#[test]
fn sampler_forward_loop_xfade_zero_loop_end_pingpong_and_long_oneshot() {
    let sr = 24_000u32;
    let key = module_sample_key(1, 1, 1);

    // 1. Forward loop with `loop_end == 0` loops full sample and `loop_xfade_ms > 0` wraps smoothly.
    let sample = synthetic_sample(2400, sr, 200.0); // exact 20 cycles in 2400 frames -> seamless loop
    let mut p = Project::empty();
    p.bpm = cadence_core::domain::Bpm::DEFAULT;
    p.bars = cadence_core::domain::BarCount::new(2).unwrap();
    p.root_midi = 60;
    p.master.out.gain = 1.0;
    let hit = note(0, 1)
        .with_velocity(Velocity::MAX)
        .with_gate(NoteGate::new(8.0).unwrap());
    p.nodes.push(Node::named(
        1,
        "Hold",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![hit.clone()],
        },
    ));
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
    p.racks.push(Rack::voice(1, "LoopSmp", rack.clone()));
    let mut lane = Lane::new(1, "Loop", 1);
    lane.placements.push(Placement::new(1, 1, 0, 32));
    p.lanes.push(lane);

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
        let smp = sampler_mut(pp_proj.racks[0].voice_patch_mut().unwrap());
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
    long_proj.bpm = cadence_core::domain::Bpm::new(60.0).unwrap(); // 1 bar = 4 s -> 4 bars = 16 s
    long_proj.bars = cadence_core::domain::BarCount::new(4).unwrap();
    long_proj.lanes[0].placements[0].length_steps = 64;
    long_proj.nodes[0].body = NodeBody::Notes {
        length_steps: 64,
        events: vec![hit],
    };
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
    *long_proj.racks[0].voice_patch_mut().unwrap() = long_rack;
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
fn render_stems_skips_voice_racks_under_muted_parent_bus() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Project::empty();
    p.bpm = cadence_core::domain::Bpm::DEFAULT;
    p.bars = cadence_core::domain::BarCount::new(1).unwrap();
    let mut rk_a = Rack::voice(1, "LeadA", RackPatch::default_synth());
    rk_a.out.output = RackRef::Rack(10);
    let rk_b = Rack::voice(2, "LeadB", RackPatch::default_synth());
    let bus = Rack::bus(10, "MutedGroup");
    p.racks = vec![rk_a, rk_b, bus];
    p.nodes.push(Node::named(
        1,
        "P",
        NodeBody::Notes {
            length_steps: 16,
            events: all_notes(16, 1),
        },
    ));
    let mut l1 = Lane::new(1, "A", 1);
    l1.placements.push(Placement::new(1, 1, 0, 16));
    let mut l2 = Lane::new(2, "B", 2);
    l2.placements.push(Placement::new(2, 1, 0, 16));
    p.lanes = vec![l1, l2];

    let mut flags = cadence_core::mixer::LiveFlags::default();
    flags.set_rack_muted(RackRef::Rack(10), true).unwrap();
    let summary = render_stems_with_samples_report(
        &p,
        &flags,
        Vec::new(),
        plain_wav(&Destination::unused(dir.path()), 24_000),
        0,
        16,
    )
    .unwrap();
    assert_eq!(
        summary.stems.len(),
        1,
        "muted parent bus must exclude child Voice stem: {:?}",
        summary.stems
    );
    assert!(summary.stems[0]
        .path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .contains("LeadB"));
}

#[test]
fn render_report_records_float_rack_headroom_and_compressor_limiter_gr_stats() {
    use cadence_core::mixer::{CompressorPatch, DrivePatch, EffectKind, LimiterPatch};

    let mut p = Project::empty();
    p.bpm = cadence_core::domain::Bpm::DEFAULT;
    p.bars = cadence_core::domain::BarCount::new(2).unwrap(); // 4 seconds (> 1.5s hold window) to prove session maxima never decay!
    p.master.out.gain = 1.0;

    let comp_id = 101_u64;
    let lim_id = 102_u64;

    let mut lead_rack = RackPatch::default_synth();
    {
        let env = amp_env_mut(&mut lead_rack);
        env.attack_ms = 1.0;
        env.sustain = 0.9;
    }
    let mut hot_rk = Rack::voice(1, "HotLead", lead_rack);
    hot_rk.out.gain = 1.0;
    hot_rk.chain = vec![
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
    p.racks = vec![hot_rk];
    p.master.chain = vec![EffectDevice {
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
    // Loud hit on bar 1 only, followed by >2.5s of quiet/silence so 1.5s live hold decays!
    let events: Vec<NoteEvent> = (0..4u32)
        .map(|step| {
            NoteEvent::degree(step, 1)
                .with_velocity(Velocity::MAX)
                .with_gate(NoteGate::new(0.9).unwrap())
        })
        .collect();
    p.nodes.push(Node::named(
        1,
        "Burst",
        NodeBody::Notes {
            length_steps: 32,
            events,
        },
    ));
    let mut lane = Lane::new(1, "Lead", 1);
    lane.placements.push(Placement::new(1, 1, 0, 32));
    p.lanes = vec![lane];

    let score = p.compile().unwrap();
    let report = render_measure_report(&score, Vec::new(), 2, 24_000).unwrap();

    // Rack report preserves session maxima even after >2.5s of silence at end of bar 2!
    let ch1 = report
        .racks
        .iter()
        .find(|c| c.rack == RackRef::Rack(1))
        .expect("rack 1 report");
    let mst = report
        .racks
        .iter()
        .find(|c| c.rack == RackRef::Master)
        .expect("master report");
    assert!(
        ch1.output_peak_hold[0] > 1.0,
        "rack 1 session output peak should exceed unity: {ch1:?}"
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
    assert_eq!(comp_rep.rack, RackRef::Rack(1));
    assert!(matches!(comp_rep.kind, EffectKind::Compressor(_)));
    assert!(
        comp_rep.max_gr_db > 2.0
            && comp_rep.avg_gr_db > 0.0
            && comp_rep.avg_gr_db <= comp_rep.max_gr_db,
        "compressor GR stats: {comp_rep:?}"
    );
    assert_eq!(lim_rep.rack, RackRef::Master);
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
    let report =
        write_stereo_wav_16bit(&Destination::unused(&wav_path), dst_sr, &resampled).unwrap();
    assert_eq!(report.frames, 2_400);
    assert!(report.peak[0] > 0.45 && report.peak[0] <= 0.52);
    let reader = hound::WavReader::open(&wav_path).unwrap();
    assert_eq!(reader.spec().sample_rate, dst_sr);
    assert_eq!(reader.spec().channels, 2);
    assert_eq!(reader.duration(), 2_400);
}

#[test]
fn plock_vs_modlane_precedence_across_module_cable_zone_and_rack_params() {
    let mut p = Project::empty();
    p.bpm = cadence_core::domain::Bpm::DEFAULT;
    p.bars = cadence_core::domain::BarCount::new(2).unwrap();
    p.end = EndRule::Loop;
    p.master.out.gain = 1.0;
    p.nodes.push(Node::named(
        1,
        "Hit",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![note(0, 1)],
        },
    ));
    // Per-hit P-lock on Filter.Cutoff (locks cutoff at ~500 Hz) and Zone.Pan (-0.5).
    p.nodes.push(Node::named(
        2,
        "CutLock",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 4,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: ModuleParam::Cutoff.normalize_with_frames(500.0, 0).unwrap(),
            }],
        },
    ));
    p.nodes.push(Node::named(
        5,
        "ZonePanLock",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 4,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: ZoneParam::Pan.normalize(-0.5),
            }],
        },
    ));
    // Continuous modulation trying to push Cutoff -> 12 kHz (must lose to P-lock!),
    // Resonance -> 0.6 (unlocked -> must win!), Zone.Pan -> +0.8 (must lose to P-lock!),
    // and Rack.Gain -> +3 dB (unlocked -> must win!).
    p.nodes.push(Node::named(
        3,
        "CutMod",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 4,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: ModuleParam::Cutoff
                    .normalize_with_frames(12_000.0, 0)
                    .unwrap(),
            }],
        },
    ));
    p.nodes.push(Node::named(
        4,
        "ResMod",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 4,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: ModuleParam::Resonance
                    .normalize_with_frames(0.6, 0)
                    .unwrap(),
            }],
        },
    ));
    p.nodes.push(Node::named(
        6,
        "ZonePanMod",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 4,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: ZoneParam::Pan.normalize(0.8),
            }],
        },
    ));
    p.nodes.push(Node::named(
        7,
        "RackGainMod",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 4,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: RackParam::Gain.normalize(3.0),
            }],
        },
    ));
    // Chain three per-note Control transforms resolved via the Rack's panel_pins.
    p.nodes.push(Node::new(
        10,
        NodeBody::Apply {
            op: TransformOp::Control {
                target: "FltCut".into(),
            },
            bypassed: false,
            main: 1,
            side: vec![2],
        },
    ));
    p.nodes.push(Node::new(
        11,
        NodeBody::Apply {
            op: TransformOp::Control {
                target: "ZonePan".into(),
            },
            bypassed: false,
            main: 10,
            side: vec![5],
        },
    ));
    p.nodes.push(Node::new(
        12,
        NodeBody::Apply {
            op: TransformOp::Control {
                target: "Cable1".into(),
            },
            bypassed: false,
            main: 11,
            side: vec![5],
        },
    ));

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
    rack.panel_pins = vec![
        PanelPin::module(1, 2, ModuleParam::Cutoff, "FltCut"),
        PanelPin::zone(1, ZoneParam::Pan, "ZonePan"),
        PanelPin::cable(1, 1, "Cable1"),
    ];

    p.racks.push(Rack::voice(1, "Smp", rack));
    p.modulations.push(Modulation {
        id: 1,
        name: "CutMod".into(),
        target: ParamRef::Module {
            rack: 1,
            zone: 1,
            module: 2,
            param: ModuleParam::Cutoff,
        },
        node: 3,
    });
    p.modulations.push(Modulation {
        id: 2,
        name: "ResMod".into(),
        target: ParamRef::Module {
            rack: 1,
            zone: 1,
            module: 2,
            param: ModuleParam::Resonance,
        },
        node: 4,
    });
    p.modulations.push(Modulation {
        id: 3,
        name: "ZonePanMod".into(),
        target: ParamRef::Zone {
            rack: 1,
            zone: 1,
            param: ZoneParam::Pan,
        },
        node: 6,
    });
    p.modulations.push(Modulation {
        id: 4,
        name: "RackGainMod".into(),
        target: ParamRef::Rack {
            rack: 1,
            param: RackParam::Gain,
        },
        node: 7,
    });
    let mut lane = Lane::new(1, "Smp", 1);
    lane.placements.push(Placement::new(1, 12, 0, 32));
    p.lanes = vec![lane];

    let score = p.compile().unwrap();
    let shared = Shared::new_arc();
    shared.playing.store(true, Ordering::Release);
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
    // Locked Zone.Pan (-0.5) beats continuous Zone.Pan ModLane (+0.8)!
    assert!(
        (active_voice.zone_pan + 0.5).abs() < 1e-3,
        "locked zone pan must stay -0.5, got {}",
        active_voice.zone_pan
    );
    // Unlocked Rack.Gain tracks continuous Rack.Gain ModLane (+3 dB -> ~1.4125 lin)!
    let expected_gain = cadence_core::dsp::db_to_lin(3.0);
    assert!(
        (active_voice.gain_scale.target() as f32 - expected_gain).abs() < 0.02,
        "unlocked Rack.Gain must track +3 dB ({expected_gain}), got {}",
        active_voice.gain_scale.target()
    );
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
    p.master.chain.push(EffectDevice {
        id: 10,
        name: "Delay".into(),
        bypassed: false,
        kind: EffectKind::Delay(DelayPatch {
            mix: 0.4,
            feedback: 0.65,
            ..DelayPatch::default()
        }),
    });
    p.master.chain.push(EffectDevice {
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
    shared.playing.store(true, Ordering::Release);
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
    crate::test_heap::assert_no_heap_operations(|| {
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
    assert!(!shared.playing.load(Ordering::Acquire));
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
    assert!(shared.playing.load(Ordering::Acquire));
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
    assert!(!shared.playing.load(Ordering::Acquire));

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
    shared.playing.store(true, Ordering::Release);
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
        sh.playing.store(true, Ordering::Release);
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
    let mut p = Project::empty();
    p.bpm = cadence_core::domain::Bpm::new(128.0).unwrap();
    p.bars = cadence_core::domain::BarCount::new(2).unwrap();
    p.end = EndRule::Loop;
    p.master.out.gain = 1.0;

    let mut smp_rack = RackPatch::default_sampler();
    {
        let smp = sampler_mut(&mut smp_rack);
        smp.path = Some("./test.wav".into());
        smp.one_shot = true;
    }

    let mut rk_synth = Rack::voice(1, "Synth", RackPatch::default_synth());
    rk_synth.out.output = RackRef::Rack(3);
    rk_synth.chain.push(EffectDevice {
        id: 10,
        name: "Comp".into(),
        bypassed: false,
        kind: EffectKind::Compressor(CompressorPatch {
            threshold_db: -18.0,
            ratio: 4.0,
            ..CompressorPatch::default()
        }),
    });
    rk_synth.out.sends.push(RackSend {
        target: 4,
        amount: 0.35,
    });
    let mut rk_smp = Rack::voice(2, "Sampler", smp_rack);
    rk_smp.out.output = RackRef::Rack(3);
    rk_smp.chain.push(EffectDevice {
        id: 11,
        name: "RackLim".into(),
        bypassed: false,
        kind: EffectKind::Limiter(LimiterPatch {
            ceiling_db: -1.0,
            input_drive_db: 2.0,
            ..LimiterPatch::default()
        }),
    });
    let mut rk_bus = Rack::bus(3, "Bus");
    rk_bus.chain.push(EffectDevice {
        id: 12,
        name: "Delay".into(),
        bypassed: false,
        kind: EffectKind::Delay(DelayPatch {
            mix: 0.35,
            feedback: 0.55,
            ..DelayPatch::default()
        }),
    });
    let mut rk_ret = Rack::return_rack(4, "Verb");
    rk_ret.chain.push(EffectDevice {
        id: 13,
        name: "Reverb".into(),
        bypassed: false,
        kind: EffectKind::Reverb(ReverbPatch {
            mix: 1.0,
            decay_seconds: 1.8,
            ..ReverbPatch::default()
        }),
    });
    p.racks = vec![rk_synth, rk_smp, rk_bus, rk_ret];
    p.master.chain.push(EffectDevice {
        id: 14,
        name: "MasterLim".into(),
        bypassed: false,
        kind: EffectKind::Limiter(LimiterPatch {
            ceiling_db: -0.5,
            input_drive_db: 3.0,
            ..LimiterPatch::default()
        }),
    });

    p.nodes.push(Node::named(
        1,
        "Notes",
        NodeBody::Notes {
            length_steps: 4,
            events: vec![note(0, 1), note(2, 5)],
        },
    ));
    let mut l1 = Lane::new(1, "Lead", 1);
    l1.placements.push(Placement::new(1, 1, 0, 32));
    let mut l2 = Lane::new(2, "Hit", 2);
    l2.placements.push(Placement::new(2, 1, 0, 32));
    p.lanes = vec![l1, l2];

    let score = p.compile().unwrap();
    let key = module_sample_key(2, 1, 1);

    for &sr in &[44_100u32, 48_000, 88_200, 96_000, 192_000] {
        let sample = synthetic_sample(4_800, 48_000, 330.0);
        let decoy = synthetic_sample(256, 48_000, 110.0);
        let bank = vec![(module_sample_key(999_999, 1, 1), decoy), (key, sample)];
        let shared = Shared::new_arc();
        shared.playing.store(true, Ordering::Release);
        let mut engine = Engine::new(score.clone(), bank, sr, Arc::clone(&shared));

        let mut peak = 0.0_f32;
        crate::test_heap::assert_no_heap_operations(|| {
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
    let bank_a = vec![
        (module_sample_key(1, 1, 1), Arc::clone(&decoy)),
        (smp_key, Arc::clone(&sample)),
    ];
    let bank_b = vec![
        (smp_key, Arc::clone(&sample)),
        (module_sample_key(u64::MAX, 1, 1), Arc::clone(&decoy)),
    ];
    let mut voice = crate::modular_voice::ModularVoice::new_boxed(
        &crate::modular_voice::ZoneTriggerSpec {
            rack_id: 2,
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
    crate::test_heap::assert_no_heap_operations(|| {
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
    let rack_id = score.racks[0].id();
    let shared = Shared::new_arc();
    shared.publish_input_tracks(&score);

    // 1. Live event mailbox overflow increments `event_overflows` cleanly without blocking.
    for i in 0..MAILBOXES {
        assert!(
            shared.push_note(KeyAction::Cue(RackAudition::Note), rack_id, 60, 0.5, None),
            "slot {i} must accept before mailbox fills"
        );
    }
    assert!(!shared.push_note(KeyAction::Cue(RackAudition::Note), rack_id, 60, 0.5, None));
    assert_eq!(shared.output.event_overflows.load(Ordering::Relaxed), 1);

    // 2. When mailboxes are saturated, `live_note_off_rack` triggers `release_all_requested`
    // fallback so a live Jam voice can NEVER stay permanently stuck.
    let rt = AudioRuntime::start_with_samples(score, Vec::new(), true).unwrap();
    assert!(rt.live_note_on_rack(rack_id, 64, 0.85, true, None));
    wait_until(|| rt.snapshot().peak > 0.02);
    // Saturate live event mailboxes faster than one silent block (~5.3 ms) and send NoteOff.
    // Using held live notes ensures `release_all_requested` releases every saturated voice immediately.
    let mut overflowed = false;
    for _ in 0..(MAILBOXES * 3) {
        if !rt.live_note_on_rack(rack_id, 60, 0.5, true, None) {
            overflowed = true;
            break;
        }
    }
    assert!(rt.live_note_off_rack(rack_id, 64));
    assert!(
        overflowed || rt.snapshot().event_overflows > 0,
        "expected mailbox saturation under burst audition pressure"
    );
    wait_until(|| rt.snapshot().peak < 0.02);

    // 3. StepScheduler sub-event overflow (> 256 sub-step events on one step) increments overflows cleanly.
    let overflow_extra = 12usize;
    let total_events = SUB_EVENT_QUEUE + overflow_extra;
    let hits = (0..total_events)
        .map(|i| {
            NoteEvent::midi(0, 60)
                .with_offset(0.25 + (i as f32 * 0.001).min(0.6))
                .with_gate(NoteGate::new(0.25).unwrap())
        })
        .collect();
    let dense = rack_project(16, hits, RackPatch::default_synth())
        .compile()
        .unwrap();
    let mut scheduler = StepScheduler::new(48_000.);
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
    shared.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score, Vec::new(), 48_000, Arc::clone(&shared));
    let tap = AudioTapHandle::from_shared(Arc::clone(&shared));
    tap.start();

    let extra_dropped = 512usize;
    // Pre-advance the tap write cursor near capacity so we exercise real `next_frame`
    // publishing across the overflow boundary without synthesizing 262k redundant frames.
    let prefill = AUDIO_TAP_CAPACITY - 16;
    shared
        .tap_spsc
        .tx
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
    let hit = |step, midi, offset| {
        NoteEvent::midi(step, midi)
            .with_offset(offset)
            .with_velocity(Velocity::new(0.85).unwrap())
            .with_gate(NoteGate::new(0.25).unwrap())
    };
    let mut p = rack_project(
        16,
        vec![hit(0, 72, 0.75), hit(2, 67, 0.50), hit(3, 60, 0.25)],
        RackPatch::default_synth(),
    );
    p.racks
        .push(Rack::voice(2, "Bass", RackPatch::default_synth()));
    p.nodes.push(Node::named(
        2,
        "Bass",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![hit(1, 48, 0.25)],
        },
    ));
    let mut bass = Lane::new(2, "Bass", 2);
    bass.placements.push(Placement::new(2, 2, 0, 32));
    p.lanes.push(bass);
    let score = p.compile().unwrap();

    let mut scheduler = StepScheduler::new(sr);
    assert_eq!(scheduler.pending_count(), 0);
    assert_eq!(scheduler.earliest_fire_frame(), u64::MAX);

    let overflows = AtomicU64::new(0);
    // Queue all four steps at one frame to test out-of-order delays and a
    // tie at frame 500 where rack 1 arrives before rack 0.
    let enqueue = |scheduler: &mut StepScheduler| {
        let mut immediate_count = 0;
        for step in 0..4 {
            scheduler.schedule_step(
                &score,
                step,
                score.step_seconds(),
                sr,
                &overflows,
                |_, _, _, _| immediate_count += 1,
            );
        }
        immediate_count
    };
    assert_eq!(enqueue(&mut scheduler), 0);
    assert_eq!(overflows.load(Ordering::Relaxed), 0);
    assert_eq!(scheduler.pending_count(), 4);
    assert_eq!(scheduler.earliest_fire_frame(), 500);

    let mut fired: Vec<(u64, u8, u8)> = Vec::new();
    for frame in 0..=1600u64 {
        scheduler.fire_due(|ev, _, _, _| {
            fired.push((frame, ev.rack_idx, ev.midi));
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
        scheduler.advance_frame();
    }

    assert_eq!(
        fired,
        vec![(500, 0, 60), (500, 1, 48), (1000, 0, 67), (1500, 0, 72)]
    );

    // clear_pending / seek / reset restore exact O(1) idle invariants.
    enqueue(&mut scheduler);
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
    let rack_id = score.racks[0].id();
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
    assert!(rt.live_note_on_rack(rack_id, 60, 0.9, true, None));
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
        .input_mode
        .store(AudioInputMode::Stereo.to_u8(), Ordering::Release);
    shared
        .capture_phase
        .store(CapturePhase::Recording as u8, Ordering::Release);
    let stereo_in: Vec<f32> = vec![0.25, -0.5, f32::NAN, 0.75, 1.0, -0.1, f32::INFINITY, 0.4];
    process_input_slice(&mut state, &shared, &stereo_in, 2, 48_000);

    let tel = shared.read_input_telemetry();
    assert_eq!(tel.status, AudioInputStatus::Running);
    assert_eq!(tel.sample_rate, 48_000);
    assert_eq!(tel.channels, 2);
    assert_eq!(tel.buffer_frames, 4);
    assert!(tel.clipped, "full-scale 1.0 sample must latch input clip");
    assert!(tel.peak_hold[0] >= 0.99);
    assert!(tel.peak_hold[1] >= 0.74);
    assert_eq!(tel.captured_frames, 4);

    // Verify captured stereo frames match sanitized input exactly.
    let mut drained = Vec::new();
    let read = shared.capture_spsc.rx.read.load(Ordering::Relaxed);
    let write = shared.capture_spsc.tx.write.load(Ordering::Acquire);
    assert_eq!(write.wrapping_sub(read), 4);
    for i in 0..4 {
        let slot = ((read + i) as usize) & crate::audio::shared::AUDIO_CAPTURE_MASK;
        drained.push([
            f32::from_bits(shared.capture_ring[slot][0].load(Ordering::Relaxed)),
            f32::from_bits(shared.capture_ring[slot][1].load(Ordering::Relaxed)),
        ]);
    }
    shared.capture_spsc.rx.read.store(write, Ordering::Release);
    assert_eq!(
        drained,
        vec![[0.25, -0.5], [0.0, 0.75], [1.0, -0.1], [0.0, 0.4]]
    );

    // 2. MonoLeft and MonoRight duplicate the chosen channel onto both L and R.
    shared
        .input_mode
        .store(AudioInputMode::MonoLeft.to_u8(), Ordering::Release);
    let interleaved = vec![0.3_f32, -0.8_f32, 0.6, -0.2];
    process_input_slice(&mut state, &shared, &interleaved, 2, 48_000);
    let r = shared.capture_spsc.rx.read.load(Ordering::Relaxed);
    let w = shared.capture_spsc.tx.write.load(Ordering::Acquire);
    assert_eq!(w.wrapping_sub(r), 2);
    let slot0 = (r as usize) & crate::audio::shared::AUDIO_CAPTURE_MASK;
    assert_eq!(
        [
            f32::from_bits(shared.capture_ring[slot0][0].load(Ordering::Relaxed)),
            f32::from_bits(shared.capture_ring[slot0][1].load(Ordering::Relaxed)),
        ],
        [0.3, 0.3]
    );
    shared.capture_spsc.rx.read.store(w, Ordering::Release);

    shared
        .input_mode
        .store(AudioInputMode::MonoRight.to_u8(), Ordering::Release);
    process_input_slice(&mut state, &shared, &interleaved, 2, 48_000);
    let r = shared.capture_spsc.rx.read.load(Ordering::Relaxed);
    let w = shared.capture_spsc.tx.write.load(Ordering::Acquire);
    let slot0 = (r as usize) & crate::audio::shared::AUDIO_CAPTURE_MASK;
    assert_eq!(
        [
            f32::from_bits(shared.capture_ring[slot0][0].load(Ordering::Relaxed)),
            f32::from_bits(shared.capture_ring[slot0][1].load(Ordering::Relaxed)),
        ],
        [-0.8, -0.8]
    );
    shared.capture_spsc.rx.read.store(w, Ordering::Release);

    // 3. Clearing input meters resets clip latch and peak holds on next callback.
    shared.input.clear_meters.store(true, Ordering::Release);
    shared.input.clipped.store(false, Ordering::Relaxed);
    let quiet = vec![0.05_f32, 0.05_f32];
    process_input_slice(&mut state, &shared, &quiet, 2, 48_000);
    let cleared = shared.read_input_telemetry();
    assert!(!cleared.clipped);
    assert!(cleared.peak_hold[0] < 0.1);

    // 4. Overflowing the capture ring without draining increments dropped counter instead of panicking.
    let head = shared.capture_spsc.tx.write.load(Ordering::Acquire);
    shared.capture_spsc.rx.read.store(
        head.wrapping_sub(AUDIO_CAPTURE_CAPACITY as u64 - 2),
        Ordering::Release,
    );
    let burst = vec![0.1_f32; 16]; // 8 stereo frames -> 2 fit, 6 dropped
    process_input_slice(&mut state, &shared, &burst, 2, 48_000);
    assert_eq!(shared.capture_spsc.tx.dropped.load(Ordering::Relaxed), 6);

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
        .input_monitor_mode
        .store(InputMonitorMode::Auto.to_u8(), Ordering::Release);
    shared
        .capture_phase
        .store(CapturePhase::Idle as u8, Ordering::Release);
    process_input_slice(&mut in_state, &shared, &tone_44k[..128], 2, 44_100);
    assert!(!shared.read_input_telemetry().monitoring);

    shared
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
        .input_monitor_mode
        .store(InputMonitorMode::On.to_u8(), Ordering::Release);
    for _ in 0..4 {
        process_input_slice(&mut in_state, &shared, &tone_44k, 2, 44_100);
    }
    let (high_water, target_depth) = crate::audio::input::monitor_watermarks(44_100.0, 1024);
    let queued_before = shared
        .monitor_spsc
        .tx
        .write
        .load(Ordering::Acquire)
        .wrapping_sub(shared.monitor_spsc.rx.read.load(Ordering::Relaxed));
    assert!(queued_before > high_water);
    let _ = drain.next_frame(&shared, 48_000.0);
    let queued_after = shared
        .monitor_spsc
        .tx
        .write
        .load(Ordering::Acquire)
        .wrapping_sub(shared.monitor_spsc.rx.read.load(Ordering::Relaxed));
    assert!(
        queued_after <= target_depth && queued_after + 4 >= target_depth,
        "drift guard must trim excess monitor latency back to target depth ({target_depth}): got {queued_after}"
    );

    // 4. Switching monitoring Off ramps smoothly down to zero (no instant click).
    shared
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
        let write_before = shared.monitor_spsc.tx.write.load(Ordering::Acquire);
        let _ = drain.next_frame(&shared, f64::from(sr));
        let queued = write_before.wrapping_sub(shared.monitor_spsc.rx.read.load(Ordering::Relaxed));
        assert!(
            queued >= (buf_frames * 2 - 4) as u64,
            "sr={sr} buf={buf_frames}: normal 2-buffer jitter falsely triggered drift trim (queued={queued})"
        );

        // Overflow past high_water -> drift guard trims cleanly to target_depth and sustains one full callback.
        while shared
            .monitor_spsc
            .tx
            .write
            .load(Ordering::Acquire)
            .wrapping_sub(shared.monitor_spsc.rx.read.load(Ordering::Relaxed))
            <= high_water
        {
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
            .output
            .buffer_frames
            .store(out_buf as u32, Ordering::Release);
        shared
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
        while shared
            .monitor_spsc
            .tx
            .write
            .load(Ordering::Acquire)
            .wrapping_sub(shared.monitor_spsc.rx.read.load(Ordering::Relaxed))
            <= high_water
        {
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
    use cadence_core::runtime::{AudioInputStatus, CaptureArmSpec, CapturePhase, CaptureSpan};

    // 120 BPM @ 16 kHz -> 16th step = 2000 frames exact.
    let sr = 16_000_u32;
    let frames_per_step = 2000_usize;
    let score = rack_project(16, Vec::new(), RackPatch::default_synth())
        .compile()
        .unwrap();
    let shared = Shared::new_arc();
    shared.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));
    let mut in_state = InputMeterState::new(sr);

    // Configure quantized punch-in at step 4, punch-out at step 8, 4 ms late.
    shared.arm_capture(CaptureArmSpec {
        quantized: true,
        punch_in_step: 4,
        punch_out_step: Some(8),
        latency_trim_ms: 4.0,
    });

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

    // The input runs late by its own 256-frame block and the 4 ms, and the 400-frame block it now
    // arrives in can straddle the end. Nothing past that is kept.
    let late = 256 + 64;
    let tail = late + 400;
    let tail_in = vec![0.25_f32; 1_000 * 2];
    process_input_slice(&mut in_state, &shared, &tail_in, 2, sr);
    let done_tel = shared.read_input_telemetry();
    assert_eq!(done_tel.capture_phase, CapturePhase::Idle);
    assert_eq!(done_tel.captured_frames, 400 + tail);
    assert_eq!(done_tel.capture_span.latency, late as i32);

    // Test finalize_recording_wav: positive trim, negative pad, exact samples, atomic 24-bit WAV + Symphonia decode.
    let dir = tempfile::tempdir().unwrap();
    let raw: Vec<[f32; 2]> = (0..4800)
        .map(|i| {
            let s = (std::f64::consts::TAU * 440.0 * i as f64 / 48_000.0).sin() as f32 * 0.5;
            [s, -s * 0.75]
        })
        .collect();

    // Positive latency trim (200 frames trimmed from head).
    let trimmed_wav = dir.path().join("take_trimmed.wav");
    let stats_trim = finalize_recording_wav(
        &raw,
        48_000,
        CaptureSpan {
            latency: 200,
            length: None,
        },
        &trimmed_wav,
    )
    .unwrap();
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

    // Verify cadence-core's Symphonia loader decodes the 24-bit WAV cleanly, with every sample as it was captured.
    let loaded =
        cadence_core::sampler::load_sample_file(&trimmed_wav, Some("./take_trimmed.wav".into()))
            .unwrap();
    assert_eq!(loaded.frames, 4600);
    assert_eq!(loaded.channels, 2);
    assert_eq!(loaded.sample_rate, 48_000);
    for (stored, captured) in loaded.left.iter().zip(&raw[200..]) {
        assert!((stored - captured[0]).abs() < 1e-6, "{stored} {captured:?}");
    }

    // Negative latency trim (-128 frames prepends 128 silent frames).
    let padded_wav = dir.path().join("take_padded.wav");
    let stats_pad = finalize_recording_wav(
        &raw,
        48_000,
        CaptureSpan {
            latency: -128,
            length: None,
        },
        &padded_wav,
    )
    .unwrap();
    assert_eq!(stats_pad.frames, 4928);
    let loaded_pad =
        cadence_core::sampler::load_sample_file(&padded_wav, Some("./take_padded.wav".into()))
            .unwrap();
    assert_eq!(loaded_pad.frames, 4928);
    assert!(loaded_pad.left[..128].iter().all(|&s| s == 0.0));
    assert!((loaded_pad.left[128 + 27] - raw[27][0]).abs() < 1e-6);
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
                muted: false,
                solo: false,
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
            panel_pins: Vec::new(),
        };

        let render_rms = |rack_cutoff: f32| -> (f64, bool) {
            let held = NoteEvent::degree(0, 1)
                .with_velocity(Velocity::MAX)
                .with_gate(NoteGate::new(1.0).unwrap());
            let mut p = rack_project(1, vec![held], make_rack(rack_cutoff));
            p.bars = cadence_core::domain::BarCount::new(1).unwrap();
            p.lanes[0].placements[0].length_steps = 16;
            let score = p.compile().unwrap();
            let shared = Shared::new_arc();
            shared.playing.store(true, Ordering::Release);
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
                        .any(|v| v.active && !v.rack_filter.is_open());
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

    let n1 = note(0, 1).with_gate(NoteGate::new(0.25).unwrap());
    let n2 = note(8, 8).with_gate(NoteGate::new(0.75).unwrap()); // +1 octave above degree 1
    let score = rack_project(16, vec![n1, n2], rack).compile().unwrap();
    let shared = Shared::new_arc();
    shared.playing.store(true, Ordering::Release);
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
    crate::test_heap::assert_no_heap_operations(|| {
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
    shared_192.playing.store(true, Ordering::Release);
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
    shared_fade.playing.store(true, Ordering::Release);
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
    crate::test_heap::assert_no_heap_operations(|| {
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
        sh.output.buffer_frames.store(512, Ordering::Release);
        let mut eng = Engine::new(dry_score, Vec::new(), sr, Arc::clone(&sh));
        assert_eq!(sh.read_health().pdc_latency_frames, 0, "sr={sr}");

        // Live-adopt a Master Limiter -> pdc_latency_frames updates to `lookahead`.
        p.master.chain.push(EffectDevice {
            id: 901,
            name: "Master Limiter".into(),
            bypassed: false,
            kind: EffectKind::Limiter(LimiterPatch::default()),
        });
        eng.publish_score_update(p.compile().unwrap(), None);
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

    // Verify the meter publication cadence across sample rates.
    for (sr, expected_meter_stride) in [
        (44_100u32, 256usize),
        (48_000, 256),
        (96_000, 512),
        (192_000, 1024),
    ] {
        let score = rack_project(16, Vec::new(), RackPatch::default_synth())
            .compile()
            .unwrap();
        let sh = Shared::new_arc();
        let mut eng = Engine::new(score, Vec::new(), sr, Arc::clone(&sh));
        let gen_start = sh.output.mixer_meter_generation.load(Ordering::Acquire);
        for _ in 0..(expected_meter_stride - 1) {
            let _ = eng.next_frame();
        }
        assert_eq!(
            sh.output.mixer_meter_generation.load(Ordering::Acquire),
            gen_start,
            "sr={sr}: meter must not publish before stride {expected_meter_stride}"
        );
        let _ = eng.next_frame();
        assert_eq!(
            sh.output.mixer_meter_generation.load(Ordering::Acquire),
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
    use crate::audio::shared::SharedRackMeter;
    use cadence_core::runtime::{AudioInputMode, InputMonitorMode};

    let sr = 48_000u32;
    let score = rack_project(16, Vec::new(), RackPatch::default_synth())
        .compile()
        .unwrap();

    let make_monitored_engine = || {
        let shared = Shared::new_arc();
        shared
            .input_mode
            .store(AudioInputMode::Stereo.to_u8(), Ordering::Release);
        shared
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
        .mixer_meters
        .iter()
        .filter_map(SharedRackMeter::read)
        .find(|m| m.rack == RackRef::Master)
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

    let mut project = Project::empty();
    project.bars = cadence_core::domain::BarCount::new(1).unwrap();
    project.racks.push(Rack::voice(1, "Sampler", track0_rack));
    project.racks.push(Rack::voice(2, "Delayed", track1_rack));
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
        position: 0.,
    };

    // Trigger one sustained voice on track 0 and advance 64 frames so it is oldest with loud last_output.
    pool.trigger_on_track(
        &ctx,
        &TriggerRequest {
            rack_index: 0,
            origin: super::voices::VoiceOrigin::Sequencer,
            live_key: None,
            midi: 60,
            velocity: 1.0,
            gate_seconds: 10.0,
            seed: 1,
            mod_pos: None,
            locks: &[],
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
                rack_index: 1,
                origin: super::voices::VoiceOrigin::Sequencer,
                live_key: None,
                midi: 60,
                velocity: 1.0,
                gate_seconds: 10.0,
                seed: (i as u32) + 2,
                mod_pos: None,
                locks: &[],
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
            rack_index: 0,
            origin: super::voices::VoiceOrigin::Sequencer,
            live_key: None,
            midi: 60,
            velocity: 1.0,
            gate_seconds: 10.0,
            seed: 101,
            mod_pos: None,
            locks: &[],
        },
    );
    for _ in 0..16 {
        pool.render_frame(&samples, None);
    }
    for i in 0..VOICES {
        pool.trigger_on_track(
            &ctx,
            &TriggerRequest {
                rack_index: 1,
                origin: super::voices::VoiceOrigin::Sequencer,
                live_key: None,
                midi: 60,
                velocity: 1.0,
                gate_seconds: 10.0,
                seed: 200 + i as u32,
                mod_pos: None,
                locks: &[],
            },
        );
    }
    let mut swapped = score.clone();
    swapped.racks.swap(0, 1);
    pool.remap_tracks(&swapped);
    let after_swap = pool.render_frame(&samples, None);
    assert!(
        after_swap.track_scope[1] > 0.0
            && (after_swap.track_scope[1] - stereo_mid_f32(after_swap.sources[1])).abs() < 1e-6,
        "reordered steal fade must follow its track_id to index 1"
    );

    let mut removed = swapped;
    removed.racks.pop();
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
        shared.playing.store(true, Ordering::Release);
        let mut engine = Engine::new(fx.score.clone(), fx.samples.clone(), sr, shared);
        crate::test_heap::assert_no_heap_operations(|| {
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
        shared.playing.store(true, Ordering::Release);
        let mut engine = Engine::new(fx.score.clone(), fx.samples.clone(), sr, shared);
        let mut rendered = vec![[0.0_f32; 2]; total_frames];
        crate::test_heap::assert_no_heap_operations(|| {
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
    let hotswap_score = crate::test_fixtures::kitchen_sink_hotswap_variant(&fx.project);

    // Render all 4 bars (64 steps) with a mid-stream live score hot-swap at step 40.
    let total_steps = 64u64;
    let swap_step = 40u64;

    let run_engine = |disable_sleep: bool| {
        let shared = Shared::new_arc();
        shared.playing.store(true, Ordering::Release);
        let mut engine = Engine::new(fx.score.clone(), fx.samples.clone(), sr, shared);
        engine.set_disable_sleep(disable_sleep);

        let mut swapped = false;
        let mut audio = Vec::with_capacity(sr as usize * 8);
        let mut chunk = [[0.0_f32; 2]; 64];

        // Pre-allocate outer Vec outside RT assertion; render steady-state blocks zero-alloc.
        let mut guard_blocks = 0usize;
        while engine.play_step() < total_steps && guard_blocks < 4096 {
            if !swapped && engine.play_step() >= swap_step {
                engine.publish_score_update(hotswap_score.clone(), None);
                swapped = true;
            }
            if !disable_sleep {
                crate::test_heap::assert_no_heap_operations(|| {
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

    // Verify rack metering parity (including muted racks' live pre-chain input metering).
    assert_eq!(sleep_ch.len(), awake_ch.len());
    assert!(sleep_ch.len() >= 10);
    for (s, a) in sleep_ch.iter().zip(awake_ch.iter()) {
        assert_eq!(s.rack, a.rack);
        assert_eq!(s.name, a.name);
        assert_eq!(s.hot, a.hot, "rack {} hot mismatch", s.name);
        assert_eq!(s.clipped, a.clipped, "rack {} clipped mismatch", s.name);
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
    edit1.racks[0].chain = vec![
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
    edit2.racks[0].chain[0] = EffectDevice {
        id: 10,
        name: "Chorus".into(),
        bypassed: false,
        kind: EffectKind::Chorus(ChorusPatch::default()),
    };
    edit2.racks[0].chain.push(EffectDevice {
        id: 12,
        name: "Verb".into(),
        bypassed: false,
        kind: EffectKind::Reverb(ReverbPatch::default()),
    });
    edit2.master.chain.push(EffectDevice {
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
        let smp = sampler_mut(reload_proj.racks[0].voice_patch_mut().unwrap());
        smp.path = Some("./test.wav".into());
        smp.sample_start = 0;
        smp.sample_end = 4_800;
        smp.loop_mode = SampleLoopMode::Forward;
        smp.loop_start = 100;
        smp.loop_end = 4_400;
        smp.one_shot = false;
    }
    reload_proj.racks[0].chain = vec![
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
    reload_proj.master.chain = vec![EffectDevice {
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
    reload_tweak.bpm = cadence_core::domain::Bpm::new(132.0).unwrap();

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
    use cadence_core::live::Performance;
    use cadence_core::material::LIVE_RING_STEPS;
    use cadence_core::mixer::LiveFlags;

    let proj = rack_project(16, all_notes(16, 1), RackPatch::default_synth());
    let flags = LiveFlags::default();
    let mut perf = Performance::new(&proj);

    // Advance past half the live ring so `live_window.start >= LIVE_RING_STEPS / 2` (512).
    let paused_step = LIVE_RING_STEPS / 2 + 28;
    perf.next_step = paused_step;
    let live_score = perf.compile(&proj, &flags, None).unwrap();
    let window = live_score.live_window.expect("live score must have window");
    assert!(window.start >= LIVE_RING_STEPS / 2);
    assert!(window.contains(paused_step));

    // Simulate a 48 kHz -> 44.1 kHz output device switch while paused at `paused_step`.
    let shared = Shared::new_arc();
    shared.sample_rate.store(48_000, Ordering::Release);
    shared
        .output
        .next_step
        .store(paused_step, Ordering::Release);
    let preserved = shared.output.next_step.load(Ordering::Acquire);
    let start_step = resolve_reconfigure_start_step(&live_score, preserved);
    assert_eq!(start_step, paused_step);

    shared.reset_for_reconfigure(start_step);
    assert_eq!(shared.output.next_step.load(Ordering::Acquire), paused_step);
    assert_eq!(
        unpack_step_position(shared.output.step_position.load(Ordering::Acquire)),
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
    perf.next_step = 0;
    let rewound_score = perf.compile(&proj, &flags, None).unwrap();
    let rewound_window = rewound_score.live_window.expect("rewound live window");
    assert_eq!(rewound_window.start, 0);
    let clamped = resolve_reconfigure_start_step(&rewound_score, LIVE_RING_STEPS + 500);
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
    let project = Project::demo();
    let score = project.compile().expect("compile demo");
    let sr_rack = score
        .racks
        .iter()
        .find(|r| r.voice().is_some())
        .expect("demo voice rack");
    let rack_id = sr_rack.id();
    let zone = &sr_rack.voice().unwrap().zones[0];
    let zone_id = zone.id;
    assert!(!zone.modules.is_empty());
    assert!(!zone.cables.is_empty());

    let sr = 48_000u32;
    let shared = Shared::new_arc();
    shared.playing.store(true, Ordering::Release);
    shared.rack_watch_zone_id.store(zone_id, Ordering::Release);
    shared.rack_watch_id.store(rack_id, Ordering::Release);
    let mut engine = Engine::new(score.clone(), Vec::new(), sr, Arc::clone(&shared));

    // Render 24 blocks (~32 ms) strictly with zero heap operations while telemetry is active.
    let mut buf = [[0.0_f32; 2]; 64];
    for _ in 0..24 {
        crate::test_heap::assert_no_heap_operations(|| {
            engine.render_block(&mut buf);
        });
    }

    let snap = engine.rack_activity_snapshot();
    assert!(snap.is_for(rack_id, zone_id));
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
    let published = shared.rack_activity.read();
    assert!(published.is_for(rack_id, zone_id));
    assert!(published.module_count > 0);

    // Pause and release voices: peaks must decay smoothly toward zero without allocations.
    shared.playing.store(false, Ordering::Release);
    engine.voice_pool_release_all_for_test();
    for _ in 0..800 {
        crate::test_heap::assert_no_heap_operations(|| {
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
    shared.rack_watch_id.store(0, Ordering::Release);
    for _ in 0..8 {
        engine.render_block(&mut buf);
    }
    assert!(!engine.rack_activity_snapshot().is_active());
    assert!(!shared.rack_activity.read().is_active());

    // Offline render helper produces authentic live telemetry for the same zone.
    let offline = render_rack_activity_snapshot(&score, Vec::new(), sr, 0, 2, rack_id, zone_id)
        .expect("offline rack activity snapshot");
    assert!(offline.is_for(rack_id, zone_id));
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
    let staccato = NoteEvent::degree(0, -7)
        .with_velocity(Velocity::MAX)
        .with_gate(NoteGate::new(0.4).unwrap());
    let mut proj = rack_project(8, vec![staccato], bass_rack);
    proj.racks
        .push(Rack::voice(2, "Idle Rack", RackPatch::default_synth()));
    let bass_id = proj.racks[0].id;
    let idle_id = proj.racks[1].id;
    let bass_ch = RackRef::Rack(bass_id);
    let score = proj.compile().expect("compile dry scope project");

    // 1. Deterministic RT-safe engine check: peak-preserving ~170 ms ring captures active
    //    audio with zero heap allocations, preserves peaks across a ~40 ms staccato gap,
    //    maintains zero crosstalk onto the idle track, and settles to exact 0.0 during a
    //    prolonged gated rest (>200 ms) while the channel meter hold stays active.
    let sr = 48_000u32;
    let shared = Shared::new_arc();
    shared.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score.clone(), Vec::new(), sr, Arc::clone(&shared));

    let read_chronological_track = |track_idx: usize| -> Vec<f32> {
        let end = shared.output.track_wave_write.load(Ordering::Acquire);
        let mut out = vec![0.0_f32; crate::audio::shared::WAVE_SAMPLES];
        Shared::read_wave_ring(&shared.track_waveform[track_idx], end, &mut out);
        out
    };

    // (a1) Active audio: render 24 * 64 = 1536 frames (~32 ms into active step 0).
    let mut buf = [[0.0_f32; 2]; 64];
    for _ in 0..24 {
        crate::test_heap::assert_no_heap_operations(|| {
            engine.render_block(&mut buf);
        });
    }
    assert_eq!(shared.output.track_count.load(Ordering::Acquire), 2);
    assert_eq!(shared.track_ids[0].load(Ordering::Relaxed), bass_id);
    assert_eq!(shared.track_ids[1].load(Ordering::Relaxed), idle_id);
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
        crate::test_heap::assert_no_heap_operations(|| {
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
        crate::test_heap::assert_no_heap_operations(|| {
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
        .mixer_meters
        .iter()
        .filter_map(crate::audio::shared::SharedRackMeter::read)
        .find(|m| m.rack == bass_ch)
        .expect("bass rack meter");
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
    use cadence_core::material::{ConductorSlots, Section, SectionInstance};
    use cadence_core::mixer::{DelayMode, DelayPatch, EffectKind};
    use cadence_core::rack::{LfoModule, LfoShape};

    // At 16 kHz:
    // - Bar 1 (steps 0..16) @ 120 BPM: 1 step = 0.125 s = 2000 frames exact -> 32_000 frames.
    // - Bar 2 (steps 16..32) @ 150 BPM: 1 step = 0.100 s = 1600 frames exact -> 25_600 frames.
    // Total = 57_600 frames exact (vs 64_000 frames if constant 120 BPM).
    let sr = 16_000u32;
    let fast_section = Section {
        id: 1,
        name: "Fast".into(),
        length_steps: 16,
        conductor: ConductorSlots {
            tempo: Some(150.0),
            ..ConductorSlots::default()
        },
        values: Vec::new(),
        node_overrides: Vec::new(),
        items: Vec::new(),
    };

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
        note(0, 1)
            .with_velocity(Velocity::new(0.95).unwrap())
            .with_gate(NoteGate::new(0.2).unwrap()),
        note(4, 1)
            .with_velocity(Velocity::new(0.95).unwrap())
            .with_gate(NoteGate::new(0.2).unwrap()),
        note(16, 1)
            .with_velocity(Velocity::new(0.95).unwrap())
            .with_gate(NoteGate::new(0.2).unwrap()),
        note(20, 1)
            .with_velocity(Velocity::new(0.95).unwrap())
            .with_gate(NoteGate::new(0.2).unwrap()),
        note(24, 1)
            .with_offset(0.5)
            .with_velocity(Velocity::new(0.95).unwrap())
            .with_gate(NoteGate::new(0.2).unwrap()),
    ];
    let mut onset_proj = rack_project(32, onset_events, perc_rack.clone());
    onset_proj.sections.push(fast_section.clone());
    onset_proj.instances.push(SectionInstance::new(1, 1, 16));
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
        note(0, 1)
            .with_velocity(Velocity::new(0.95).unwrap())
            .with_gate(NoteGate::new(0.2).unwrap()), // frame 0 -> 120 BPM 2-step echo at 4_000
        note(18, 1)
            .with_velocity(Velocity::new(0.95).unwrap())
            .with_gate(NoteGate::new(0.2).unwrap()), // frame 35_200 -> 150 BPM 2-step echo at 38_400 (not 39_200!)
    ];
    let mut delay_proj = rack_project(32, delay_events, perc_rack);
    delay_proj.racks[0].chain.push(EffectDevice {
        id: 501,
        name: "SyncDelay".into(),
        bypassed: false,
        kind: EffectKind::Delay(DelayPatch {
            mode: DelayMode::Stereo,
            steps: 2.0,
            feedback: 0.0,
            mix: 1.0,
            tone_hz: 18_000.0,
        }),
    });
    delay_proj.sections.push(fast_section.clone());
    delay_proj.instances.push(SectionInstance::new(1, 1, 16));
    let delay_score = delay_proj.compile().unwrap();

    let shared_delay = Shared::new_arc();
    shared_delay.playing.store(true, Ordering::Release);
    let mut delay_engine = Engine::new(delay_score, Vec::new(), sr, Arc::clone(&shared_delay));
    let mut delay_out = vec![[0.0_f32; 2]; 57_600];
    let mut bpm_at_bar1 = 0.0_f64;
    let mut bpm_at_bar2 = 0.0_f64;
    crate::test_heap::assert_no_heap_operations(|| {
        let mut pos = 0usize;
        while pos < delay_out.len() {
            let chunk = (delay_out.len() - pos).min(64);
            delay_engine.render_block(&mut delay_out[pos..pos + chunk]);
            if pos == 1_024 {
                bpm_at_bar1 =
                    f64::from_bits(shared_delay.output.active_bpm_bits.load(Ordering::Acquire));
            }
            if pos == 33_024 {
                bpm_at_bar2 =
                    f64::from_bits(shared_delay.output.active_bpm_bits.load(Ordering::Acquire));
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
            muted: false,
            solo: false,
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
        panel_pins: Vec::new(),
    };
    let held_note = note(0, 1)
        .with_velocity(Velocity::MAX)
        .with_gate(NoteGate::new(32.0).unwrap());
    let mut lfo_proj = rack_project(32, vec![held_note], lfo_rack);
    lfo_proj.sections.push(fast_section);
    lfo_proj.instances.push(SectionInstance::new(1, 1, 16));
    let lfo_score = lfo_proj.compile().unwrap();

    let shared_lfo = Shared::new_arc();
    shared_lfo.playing.store(true, Ordering::Release);
    let mut lfo_engine = Engine::new(lfo_score, Vec::new(), sr, Arc::clone(&shared_lfo));
    let mut lfo_out = vec![[0.0_f32; 2]; 57_600];
    crate::test_heap::assert_no_heap_operations(|| {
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
    let mut p = Project::empty();
    p.bpm = cadence_core::domain::Bpm::DEFAULT;
    p.bars = cadence_core::domain::BarCount::new(1).unwrap();
    p.end = EndRule::Loop;
    p.master.out.gain = 1.0;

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
            muted: false,
            solo: false,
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
        panel_pins: Vec::new(),
    };
    // Silence Rack 1 strip gain so Master output reflects strictly Rack 2 ("Pad"),
    // while Rack 1 still triggers every score event and its lane duck triggers.
    let mut rk_kit = Rack::voice(1, "SharedKit", RackPatch::default_synth());
    rk_kit.out.gain = 0.0;
    let rk_pad = Rack::voice(2, "Pad", pad_rack);
    p.racks = vec![rk_kit, rk_pad];

    // Node 1 (KickLane): downbeats at steps 0, 8 AND a sub-step hit at step 14 + offset 0.5!
    // Node 2 (HatLane, sharing Instrument 1): hits at steps 4, 12 — must NOT trigger the duck!
    // Node 3 (PadLane, Instrument 2): continuous steady tone across the whole bar.
    p.nodes = vec![
        Node::named(
            1,
            "KickHits",
            NodeBody::Notes {
                length_steps: 16,
                events: vec![
                    NoteEvent::midi(0, drum_midi::BD).with_velocity(Velocity::new(0.95).unwrap()),
                    NoteEvent::midi(8, drum_midi::BD).with_velocity(Velocity::new(0.95).unwrap()),
                    NoteEvent::midi(14, drum_midi::BD)
                        .with_offset(0.5)
                        .with_velocity(Velocity::new(0.95).unwrap()),
                ],
            },
        ),
        Node::named(
            2,
            "HatHits",
            NodeBody::Notes {
                length_steps: 16,
                events: vec![
                    NoteEvent::midi(4, drum_midi::CH).with_velocity(Velocity::new(0.9).unwrap()),
                    NoteEvent::midi(12, drum_midi::CH).with_velocity(Velocity::new(0.9).unwrap()),
                ],
            },
        ),
        Node::named(
            3,
            "PadHold",
            NodeBody::Notes {
                length_steps: 16,
                events: vec![NoteEvent::midi(0, 60)
                    .with_velocity(Velocity::MAX)
                    .with_gate(NoteGate::new(16.0).unwrap())],
            },
        ),
    ];

    let mut kick_lane = Lane::new(1, "KickLane", 1);
    kick_lane.placements.push(Placement::new(1, 1, 0, 16));
    let mut hat_lane = Lane::new(2, "HatLane", 1);
    hat_lane.placements.push(Placement::new(2, 2, 0, 16));
    let mut pad_lane = Lane::new(3, "PadLane", 2);
    pad_lane.placements.push(Placement::new(3, 3, 0, 16));
    p.lanes = vec![kick_lane, hat_lane, pad_lane];

    p.ducks.push(Duck {
        id: 1,
        name: "KickDuckPad".into(),
        source_lane: 1,
        target: RackRef::Rack(2),
        depth: 0.85,
        recovery_ms: 80.0,
    });

    let score = p.compile().unwrap();
    // Confirm both lanes compiled onto rack_idx 0 with distinct lane_id tags.
    assert!(score
        .step_events(0)
        .iter()
        .any(|e| e.rack_idx == 0 && e.lane_id == Some(1)));
    assert!(score
        .step_events(4)
        .iter()
        .any(|e| e.rack_idx == 0 && e.lane_id == Some(2)));
    assert!(score
        .step_events(14)
        .iter()
        .any(|e| e.rack_idx == 0 && e.lane_id == Some(1) && (e.offset - 0.5).abs() < 1e-4));

    let shared = Shared::new_arc();
    shared.playing.store(true, Ordering::Release);
    let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));
    let mut out = vec![[0.0_f32; 2]; 32_000];
    crate::test_heap::assert_no_heap_operations(|| {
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
fn muted_rack_audition_routes_to_cue_bus_with_dry_scope_and_rack_activity() {
    use cadence_core::material::Project;
    use cadence_core::mixer::{LiveFlags, Rack, RackRef};
    use cadence_core::rack::{ModuleKind, RackPatch};

    let mut p = Project::empty();
    let mut rack = RackPatch::default_synth();
    if let Some(ModuleKind::Env(env)) = rack.zones[0]
        .modules
        .iter_mut()
        .find_map(|m| matches!(m.kind, ModuleKind::Env(_)).then_some(&mut m.kind))
    {
        env.attack_ms = 5.0;
        env.decay_ms = 100.0;
        env.sustain = 0.8;
        env.release_ms = 120.0;
    }
    p.racks.push(Rack::voice(27, "Vocal Synth", rack));
    let mut flags = LiveFlags::default();
    flags.set_rack_muted(RackRef::Rack(27), true).unwrap();
    let score = p.compile_with_flags(&flags).unwrap();
    let zone_id = score.racks[0].voice().unwrap().zones[0].id;

    let rt = AudioRuntime::start_with_samples(score, Vec::new(), true).unwrap();
    rt.set_rack_activity_watch(Some((27, zone_id)));
    assert_eq!(rt.audition_generation(), 0);
    assert!(!rt.snapshot().audition_active);

    // Enqueue audition on muted rack: `audition_active` must be true immediately
    // via `audition_pending` (zero async false-inactive race) and generation increments.
    assert!(rt.audition_rack(27, RackAudition::Note, 60, 0.9));
    let expected_gen = rt.audition_generation();
    assert_eq!(expected_gen, 1);
    let immediate = rt.snapshot();
    assert!(
        immediate.audition_active,
        "snapshot immediately after enqueue must report audition_active = true"
    );
    assert_eq!(immediate.audition_generation, expected_gen);

    // Wait for audio thread to render muted-rack audition through post-mute cue bus.
    wait_until(|| {
        let s = rt.snapshot();
        let dry_peak = s
            .track_waveforms
            .first()
            .map_or(0.0_f32, |w| w.iter().fold(0.0_f32, |a, &x| a.max(x.abs())));
        let mod_peak = s.rack_activity.module_peaks[..usize::from(s.rack_activity.module_count)]
            .iter()
            .fold(0.0_f32, |a, &x| a.max(x));
        s.audition_active && s.peak > 0.02 && dry_peak > 0.02 && mod_peak > 0.02
    });

    // Explicit stop_audition() clears audition_active promptly and silences output.
    rt.stop_audition();
    wait_until(|| !rt.snapshot().audition_active);
    let master_meter = rt
        .snapshot()
        .rack_meters
        .into_iter()
        .find(|m| m.rack == RackRef::Master)
        .expect("master meter present");
    assert!(master_meter.stereo_correlation.is_finite());
    assert!(master_meter.output_rms[0].is_finite() && master_meter.output_rms[1].is_finite());
}

#[test]
fn rack_audition_uses_attack_aware_gate_preserves_release_tail_and_clears_on_stop() {
    use super::voice_pool::audition_gate_seconds;
    use cadence_core::material::Project;
    use cadence_core::mixer::Rack;
    use cadence_core::rack::{compile_zone_graph, ModuleKind, RackPatch};

    let sr = 24_000u32;
    let mut p = Project::empty();
    let mut rack = RackPatch::default_synth();
    if let Some(ModuleKind::Env(env)) = rack.zones[0]
        .modules
        .iter_mut()
        .find_map(|m| matches!(m.kind, ModuleKind::Env(_)).then_some(&mut m.kind))
    {
        env.attack_ms = 700.0;
        env.decay_ms = 50.0;
        env.sustain = 0.85;
        env.release_ms = 300.0;
    }
    let zone = &rack.zones[0];
    let graph = compile_zone_graph(zone).unwrap();
    let gate_s = audition_gate_seconds(zone, &graph);
    assert!(
        (gate_s - 1.0).abs() < 1e-6,
        "700 ms attack must yield 1.0 s audition gate (0.7 + 0.3), got {gate_s}"
    );

    p.racks.push(Rack::voice(1, "SlowPad", rack));
    let score = p.compile().unwrap();
    let shared = Shared::new_arc();
    let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));

    assert!(shared.push_note(KeyAction::Cue(RackAudition::Note), 1, 60, 0.9, None));
    engine.poll_controls();
    assert!(shared.audition_active());
    assert!(!shared.audition_pending());

    let render_ms = |eng: &mut Engine, ms: usize| -> f32 {
        let total = (sr as usize * ms) / 1000;
        let mut blk = [[0.0_f32; 2]; 64];
        let mut peak = 0.0_f32;
        let mut done = 0usize;
        while done < total {
            let chunk = (total - done).min(64);
            eng.render_block(&mut blk[..chunk]);
            for &[l, r] in &blk[..chunk] {
                peak = peak.max(l.abs()).max(r.abs());
            }
            done += chunk;
        }
        peak
    };

    // At 250 ms (mid-way through the 700 ms attack, well inside the 1.0 s attack-aware gate),
    // the slow pad is still rising and must not release yet.
    let early_peak = render_ms(&mut engine, 250);
    assert!(shared.audition_active());
    // At 800 ms (past 700 ms attack, inside 1.0 s gate), pad reaches full bloom well above early_peak!
    let _ = render_ms(&mut engine, 500);
    let bloom_peak = render_ms(&mut engine, 100);
    assert!(
        bloom_peak > early_peak * 1.5 && bloom_peak > 0.05,
        "attack-aware 1.0 s gate must let 700 ms attack bloom: early={early_peak}, bloom={bloom_peak}"
    );
    assert!(shared.audition_active());

    // Advance past 1.0 s gate into the 300 ms natural release tail (~1.15 s total):
    // `audition_active` MUST stay true throughout the audible natural release!
    let _ = render_ms(&mut engine, 250);
    let release_peak = render_ms(&mut engine, 50);
    assert!(
        release_peak > 0.01,
        "expected audible natural release tail at 1.15 s, got {release_peak}"
    );
    assert!(
        shared.audition_active(),
        "audition_active must stay true during natural release tail"
    );

    // Wait for natural release tail to finish: audition_active must drop cleanly to false.
    let _ = render_ms(&mut engine, 2_500);
    assert!(
        !shared.audition_active(),
        "audition_active must clear automatically once natural release retires"
    );

    // Re-trigger audition and verify explicit AuditionKind::Stop clears audition_active immediately.
    assert!(shared.push_note(KeyAction::Cue(RackAudition::Note), 1, 60, 0.9, None));
    engine.poll_controls();
    assert!(shared.audition_active());
    let _ = render_ms(&mut engine, 100);
    let seq = shared.event_sequence.fetch_add(1, Ordering::AcqRel) + 1;
    shared
        .audition_slot
        .publish(Some(crate::audio::shared::AuditionRequest {
            kind: crate::audio::shared::AuditionKind::Stop,
            sequence: seq,
            project_generation: shared.input_generation.load(Ordering::Acquire),
            audition_generation: 0,
        }));
    engine.poll_controls();
    assert!(
        !shared.audition_active(),
        "explicit stop_audition must clear audition_active immediately"
    );
}

#[test]
fn non_sustained_live_notes_are_polyphonic_and_do_not_cancel_or_mutate_audition() {
    use cadence_core::material::Project;
    use cadence_core::mixer::Rack;
    use cadence_core::rack::{ModuleKind, RackPatch};

    let sr = 24_000u32;
    let mut p = Project::empty();
    let mut rack = RackPatch::default_synth();
    if let Some(ModuleKind::Env(env)) = rack.zones[0]
        .modules
        .iter_mut()
        .find_map(|m| matches!(m.kind, ModuleKind::Env(_)).then_some(&mut m.kind))
    {
        env.attack_ms = 2.0;
        env.decay_ms = 150.0;
        env.sustain = 0.8;
        env.release_ms = 120.0;
    }
    p.racks.push(Rack::voice(1, "Poly", rack));
    let score = p.compile().unwrap();

    // 1. Live runtime: non-sustained live notes must NOT touch audition_generation or audition_active,
    //    and must sound polyphonically without cancelling an active audition.
    let rt = AudioRuntime::start_with_samples(score.clone(), Vec::new(), true).unwrap();
    assert_eq!(rt.audition_generation(), 0);
    assert!(rt.live_note_on_rack(1, 60, 1.0, false, None));
    assert!(rt.live_note_on_rack(1, 64, 1.0, false, None));
    assert!(rt.live_note_on_rack(1, 67, 1.0, false, None));
    assert_eq!(
        rt.audition_generation(),
        0,
        "live_note_on_rack(sustain=false) must not increment audition_generation"
    );
    wait_until(|| rt.snapshot().peak > 0.02);
    assert!(
        !rt.snapshot().audition_active,
        "live_note_on_rack(sustain=false) must not set audition_active"
    );

    // 2. Direct Engine check: 3 simultaneous non-sustained live notes spawn 3 active voices,
    //    preserve an active audition voice, and apply full velocity.
    let shared = Shared::new_arc();
    let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));
    assert!(shared.push_note(KeyAction::Cue(RackAudition::Note), 1, 48, 1., None));
    engine.poll_controls();
    assert!(shared.audition_active());

    for midi in [60, 64, 67] {
        assert!(shared.push_note(KeyAction::Hit, 1, midi, 1., None));
    }
    engine.poll_controls();
    let active_voices: usize = engine.voices().iter().filter(|v| v.active).count();
    assert_eq!(
        active_voices, 4,
        "1 audition + 3 non-sustained live notes must all remain active polyphonically"
    );
    assert!(
        shared.audition_active(),
        "non-sustained live notes must not cancel an active audition"
    );
}

#[test]
fn overload_circuit_breaker_clears_scopes_prevents_zombie_voices_and_recovers_on_audition_or_live_note(
) {
    use crate::audio::runtime::{render_output_slice_with_elapsed, CallbackWatchdog};
    use cadence_core::material::Project;
    use cadence_core::mixer::Rack;
    use cadence_core::rack::RackPatch;

    let sr = 48_000u32;
    let frames = 512usize;
    let channels = 2usize;
    let budget = Duration::from_secs_f64(frames as f64 / f64::from(sr));

    let mut p = Project::empty();
    p.racks
        .push(Rack::voice(1, "Lead", RackPatch::default_synth()));
    let score = p.compile().unwrap();

    let shared = Shared::new_arc();
    let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));
    let mut watchdog = CallbackWatchdog::new();
    let mut buf = vec![0.0_f32; frames * channels];

    // Start an audition so master waveform, dry track_waveform, and audition_active are all populated.
    let vel = 0.92;
    assert!(shared.push_note(KeyAction::Cue(RackAudition::Note), 1, 60, vel, None));
    render_output_slice_with_elapsed(
        &mut engine,
        &mut watchdog,
        &shared,
        &mut buf,
        channels,
        sr,
        || budget.mul_f64(0.2),
    );
    assert!(shared.audition_active());
    assert!(
        shared
            .waveform
            .iter()
            .any(|s| f32::from_bits(s.load(Ordering::Relaxed)).abs() > 1e-4),
        "expected non-zero master waveform before overload"
    );
    assert!(
        shared.track_waveform[0]
            .iter()
            .any(|s| f32::from_bits(s.load(Ordering::Relaxed)).abs() > 1e-4),
        "expected non-zero dry track_waveform before overload"
    );

    // Severe callback stall trips overload circuit breaker -> zeroes scopes & clears audition state.
    render_output_slice_with_elapsed(
        &mut engine,
        &mut watchdog,
        &shared,
        &mut buf,
        channels,
        sr,
        || budget.mul_f64(5.0),
    );
    assert!(shared.output.overload_tripped.load(Ordering::Acquire));
    assert!(!shared.audition_active());
    assert!(!shared.audition_pending());
    assert!(
        shared
            .waveform
            .iter()
            .all(|s| f32::from_bits(s.load(Ordering::Relaxed)) == 0.0),
        "overload silence_in_place must zero master waveform"
    );
    assert!(
        shared.track_waveform[0]
            .iter()
            .all(|s| f32::from_bits(s.load(Ordering::Relaxed)) == 0.0),
        "overload silence_in_place must zero dry track_waveform"
    );
    assert!(engine.voices().iter().all(|v| !v.active));

    // Non-clearing NoteOff while tripped must keep overload latched with zero zombie voices.
    assert!(shared.push_note(KeyAction::Release, 1, 60, 0., None));
    buf.fill(0.5);
    render_output_slice_with_elapsed(
        &mut engine,
        &mut watchdog,
        &shared,
        &mut buf,
        channels,
        sr,
        || budget.mul_f64(0.05),
    );
    assert!(shared.output.overload_tripped.load(Ordering::Acquire));
    assert!(buf.iter().all(|&s| s == 0.0));
    assert!(engine.voices().iter().all(|v| !v.active));

    // Explicit fresh audition while tripped clears overload_tripped and produces audible audio!
    assert!(shared.push_note(KeyAction::Cue(RackAudition::Note), 1, 60, vel, None));
    render_output_slice_with_elapsed(
        &mut engine,
        &mut watchdog,
        &shared,
        &mut buf,
        channels,
        sr,
        || budget.mul_f64(0.2),
    );
    assert!(
        !shared.output.overload_tripped.load(Ordering::Acquire),
        "explicit fresh audition must clear overload_tripped"
    );
    assert!(
        buf.iter().fold(0.0_f32, |a, &s| a.max(s.abs())) > 0.02,
        "fresh audition after overload recovery must emit audio"
    );

    // Re-trip overload and verify live_note_on_instrument (tag=7) also clears overload cleanly.
    render_output_slice_with_elapsed(
        &mut engine,
        &mut watchdog,
        &shared,
        &mut buf,
        channels,
        sr,
        || budget.mul_f64(5.0),
    );
    assert!(shared.output.overload_tripped.load(Ordering::Acquire));
    assert!(shared.push_note(KeyAction::Hit, 1, 64, vel, None));
    render_output_slice_with_elapsed(
        &mut engine,
        &mut watchdog,
        &shared,
        &mut buf,
        channels,
        sr,
        || budget.mul_f64(0.2),
    );
    assert!(
        !shared.output.overload_tripped.load(Ordering::Acquire),
        "explicit fresh live note-on must clear overload_tripped"
    );
    assert!(buf.iter().fold(0.0_f32, |a, &s| a.max(s.abs())) > 0.02);
}

#[test]
fn render_stems_with_grooves_uses_explicit_groove_bank_and_supports_high_sample_rate() {
    use cadence_core::filter_patterns::{FilterEnvPreset, FilterGrooveCatalog};
    use cadence_core::material::{Lane, Node, Placement, Project};
    use cadence_core::mixer::{EffectDevice, EffectKind, FilterPatch, LiveFlags, Rack};
    use cadence_core::rack::RackPatch;

    let mut p = Project::empty();
    p.bars = cadence_core::domain::BarCount::new(1).unwrap();
    let mut rk = Rack::voice(1, "Acid", RackPatch::default_synth());
    rk.chain.push(EffectDevice {
        id: 10,
        name: "Filter".into(),
        bypassed: false,
        kind: EffectKind::Filter(FilterPatch {
            env_pattern: 0,
            cutoff_hz: 180.0,
            env_amount: 1.0,
            resonance: 0.4,
            ..FilterPatch::default()
        }),
    });
    p.racks.push(rk);
    p.nodes = vec![Node::named(
        1,
        "Notes",
        NodeBody::Notes {
            length_steps: 16,
            events: all_notes(16, 1),
        },
    )];
    let mut lane = Lane::new(1, "Main", 1);
    lane.placements.push(Placement::new(1, 1, 0, 16));
    p.lanes = vec![lane];

    let silent_groove = FilterGrooveCatalog::from_grooves(vec![FilterEnvPreset {
        id: 0,
        name: "FlatZero".into(),
        category: "Test".into(),
        resolution: 16,
        length: 16,
        steps: vec![0; 16],
        smooth_attack: false,
    }])
    .unwrap();
    let bright_groove = FilterGrooveCatalog::from_grooves(vec![FilterEnvPreset {
        id: 0,
        name: "WideOpen".into(),
        category: "Test".into(),
        resolution: 16,
        length: 16,
        steps: vec![127; 16],
        smooth_attack: false,
    }])
    .unwrap();

    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    let flags = LiveFlags::default();

    let sum_a = render_stems_with_grooves_and_samples_report(
        &p,
        &flags,
        &silent_groove.compiled_bank(),
        Vec::new(),
        plain_wav(&Destination::unused(dir_a.path()), 24_000),
        0,
        16,
    )
    .unwrap();
    let sum_b = render_stems_with_grooves_and_samples_report(
        &p,
        &flags,
        &bright_groove.compiled_bank(),
        Vec::new(),
        plain_wav(&Destination::unused(dir_b.path()), 24_000),
        0,
        16,
    )
    .unwrap();

    assert_eq!(sum_a.stems.len(), 1);
    assert_eq!(sum_b.stems.len(), 1);
    assert!(sum_a.master.path.is_file() && sum_a.stems[0].path.is_file());
    let stem_bytes_a = std::fs::read(&sum_a.stems[0].path).unwrap();
    let stem_bytes_b = std::fs::read(&sum_b.stems[0].path).unwrap();
    assert_ne!(
        stem_bytes_a, stem_bytes_b,
        "explicit groove bank must affect compiled filter groove in stem exports"
    );

    // High sample rate up to MAX_AUDIO_SAMPLE_RATE (384 kHz) is accepted cleanly.
    let score = p.compile().unwrap();
    let report_384k = render_schedule_measure(&[(0, &score)], 0, 1, Vec::new(), 384_000).unwrap();
    assert_eq!(report_384k.sample_rate, 384_000);
    assert!(report_384k.frames > 0);
}

#[test]
fn post_cutoff_audition_request_survives_simultaneous_transport_reset() {
    use crate::audio::shared::{AuditionKind, AuditionRequest};
    use cadence_core::rack::{compile_zone_graph, RackPatch};

    let sr = 24_000u32;
    let score = rack_project(16, Vec::new(), RackPatch::default_synth())
        .compile()
        .unwrap();
    let shared = Shared::new_arc();
    let mut engine = Engine::new(score, Vec::new(), sr, Arc::clone(&shared));

    // Producer posts Reset (seq 1), then RT snapshots `cutoff = 1` right before producer
    // publishes a newer AuditionRequest (seq 2) into `audition_slot`.
    assert!(shared.push_transport(TransportIntent::Reset { step: 0 }));
    let cutoff_seq = shared.event_sequence.load(Ordering::Acquire);
    let post_reset_seq = cutoff_seq + 1;
    let aud_gen = shared.mark_audition_pending_at(post_reset_seq);
    let patch = RackPatch::default_synth();
    let compiled_zones = vec![compile_zone_graph(&patch.zones[0]).unwrap()];
    shared.audition_slot.publish(Some(AuditionRequest {
        kind: AuditionKind::Rack {
            samples: Vec::new(),
            patch,
            compiled_zones,
            midi: 60,
            velocity: 0.9,
        },
        sequence: post_reset_seq,
        project_generation: shared.input_generation.load(Ordering::Acquire),
        audition_generation: aud_gen,
    }));

    // Poll 1: `event_sequence` is still `cutoff_seq`, so Reset drains while the seq-2
    // audition is popped from `audition_slot` and deferred (`post_reset_seq > cutoff_seq`).
    engine.poll_controls();
    assert!(
        shared.audition_pending(),
        "post-Reset audition pending generation must survive Reset"
    );
    assert!(!shared.audition_active());

    // Advance producer `event_sequence` to `post_reset_seq` so Poll 2 crosses the cutoff.
    shared
        .event_sequence
        .store(post_reset_seq, Ordering::Release);
    engine.poll_controls();
    assert!(
        shared.audition_active(),
        "deferred post-Reset audition must trigger on the following poll instead of being dropped"
    );
    assert!(!shared.audition_pending());
}

#[test]
fn schedule_segment_rendering_adopts_mid_take_sample_swaps() {
    use crate::audio::render_schedule_segments_f32;
    use cadence_core::assets::{load_project_samples, ScheduleSampleLoadReport};
    use cadence_core::sampler::{encode_wav_with_metadata_bytes, SampleLibrary, SampleMetadata};
    use cadence_core::wav::WavFormat;

    let dir = tempfile::tempdir().unwrap();
    let quiet_sine: Vec<f32> = (0..4096)
        .map(|i| ((i as f32 * 0.15).sin()) * 0.15)
        .collect();
    let loud_sine: Vec<f32> = (0..4096)
        .map(|i| ((i as f32 * 0.15).sin()) * 0.85)
        .collect();
    let bytes_quiet = encode_wav_with_metadata_bytes(
        &quiet_sine,
        None,
        24_000,
        WavFormat::Pcm16 { dither: false },
        &SampleMetadata::default(),
    )
    .unwrap();
    let bytes_loud = encode_wav_with_metadata_bytes(
        &loud_sine,
        None,
        24_000,
        WavFormat::Pcm16 { dither: false },
        &SampleMetadata::default(),
    )
    .unwrap();
    std::fs::write(dir.path().join("quiet.wav"), bytes_quiet).unwrap();
    std::fs::write(dir.path().join("loud.wav"), bytes_loud).unwrap();

    let mk_score = |rel: &str| {
        let mut rack = RackPatch::default_sampler();
        {
            let (_, _, smp) = rack.sampler_modules_mut().next().unwrap();
            smp.path = Some(rel.into());
            smp.one_shot = true;
        }
        let mut p = rack_project(8, vec![note(0, 1), note(4, 1)], rack);
        p.bars = cadence_core::domain::BarCount::new(1).unwrap();
        p.lanes[0].placements[0].length_steps = 8;
        p.compile().unwrap()
    };
    let score_a = mk_score("./quiet.wav");
    let score_b = mk_score("./loud.wav");
    let mut lib = SampleLibrary::from_roots_only(&[], Some(&dir.path().join("project.json")));
    let loaded: ScheduleSampleLoadReport = [&score_a, &score_b]
        .into_iter()
        .map(|s| load_project_samples(s, &mut lib))
        .collect();
    loaded.ensure_ready().unwrap();

    let (_, selected) = render_schedule_segments_f32(
        &[(0, &score_a), (4, &score_b)],
        loaded.segments.clone(),
        4,
        4,
        24_000,
    )
    .unwrap();
    let (_, expected) =
        render_schedule_f32(&[(4, &score_b)], 4, 4, loaded.segments[1].clone(), 24_000).unwrap();
    assert_eq!(selected, expected);

    let (_, frames) = render_schedule_segments_f32(
        &[(0, &score_a), (4, &score_b)],
        loaded.segments,
        0,
        8,
        24_000,
    )
    .unwrap();
    let mid = frames.len() / 2;
    let peak_first = frames[..mid - 64]
        .iter()
        .map(|f| f[0].abs())
        .fold(0.0_f32, f32::max);
    let peak_second = frames[mid..]
        .iter()
        .map(|f| f[0].abs())
        .fold(0.0_f32, f32::max);
    assert!(
        peak_first > 0.03 && peak_second > peak_first * 3.0,
        "mid-schedule sample swap on identical module slot must switch sample buffer: first={peak_first}, second={peak_second}"
    );
}

#[test]
fn multi_sampler_zone_root_midi_preserves_relative_sampler_pitch_offsets() {
    use cadence_core::params::{InstrumentParam, ModuleParam, ZoneParam};
    use cadence_core::rack::{
        InPort, ModuleKind, PatchCable, RackModule, RackPatch, RackZone, SamplerModule,
    };

    let mut zone = RackZone::blank_sample(1, "Layered");
    zone.root_midi = 60;
    zone.modules = vec![
        RackModule::new(
            1,
            "LowLayer",
            ModuleKind::Sampler(SamplerModule {
                root_midi: 60,
                ..SamplerModule::default()
            }),
        ),
        RackModule::new(
            2,
            "HighLayer",
            ModuleKind::Sampler(SamplerModule {
                root_midi: 72,
                ..SamplerModule::default()
            }),
        ),
        RackModule::new(3, "Out", ModuleKind::Out(Default::default())),
    ];
    zone.cables = vec![
        PatchCable::new(1, 1, 3, InPort::In, 0.5),
        PatchCable::new(2, 2, 3, InPort::In, 0.5),
    ];
    let mut patch = RackPatch::default_sampler();
    patch.zones = vec![zone];

    // 1. Per-module RootMidi write must NOT overwrite zone.root_midi or sibling samplers.
    patch
        .write_param_native(
            InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::RootMidi,
            },
            76.0,
        )
        .unwrap();
    assert_eq!(patch.zones[0].root_midi, 60);
    assert_eq!(
        patch.read_param_native(InstrumentParam::Module {
            zone: 1,
            module: 1,
            param: ModuleParam::RootMidi,
        }),
        Some(60.0)
    );
    assert_eq!(
        patch.read_param_native(InstrumentParam::Module {
            zone: 1,
            module: 2,
            param: ModuleParam::RootMidi,
        }),
        Some(76.0)
    );

    // 2. ZoneParam::RootMidi shifts all samplers by the relative delta (+4 st -> 64 and 80).
    patch
        .write_param_native(
            InstrumentParam::Zone {
                zone: 1,
                param: ZoneParam::RootMidi,
            },
            64.0,
        )
        .unwrap();
    assert_eq!(patch.zones[0].root_midi, 64);
    assert_eq!(
        patch.read_param_native(InstrumentParam::Module {
            zone: 1,
            module: 1,
            param: ModuleParam::RootMidi,
        }),
        Some(64.0)
    );
    assert_eq!(
        patch.read_param_native(InstrumentParam::Module {
            zone: 1,
            module: 2,
            param: ModuleParam::RootMidi,
        }),
        Some(80.0)
    );
}

#[test]
fn input_meter_flushes_tiny_decaying_peaks_to_exact_zero() {
    use crate::audio::input::{process_input_slice, InputMeterState};

    let shared = Shared::new_arc();
    let sr = 48_000_u32;
    let mut state = InputMeterState::new(sr);

    // Excite both channels with a short pulse so the peak follower rises cleanly.
    let burst = [0.5_f32, -0.25_f32, 0.5, -0.25];
    process_input_slice(&mut state, &shared, &burst, 2, sr);
    let initial = shared.read_input_telemetry().peak;
    assert!(initial[0] >= 0.49 && initial[1] >= 0.24);

    // Feed ~4.5 seconds of silence: exponential 220 ms decay must flush cleanly to exact 0.0
    // below TAIL_SILENCE_FLOOR_F32 without ever lingering in subnormal f32 values.
    let silence = [0.0_f32; 512];
    for _ in 0..850 {
        process_input_slice(&mut state, &shared, &silence, 2, sr);
        let p = shared.read_input_telemetry().peak;
        assert!(!p[0].is_subnormal() && !p[1].is_subnormal());
    }
    assert_eq!(shared.read_input_telemetry().peak, [0.0, 0.0]);

    // Sub-floor input impulses also flush immediately to exact 0.0.
    let tiny = [1e-10_f32, -1e-10_f32];
    process_input_slice(&mut state, &shared, &tiny, 2, sr);
    assert_eq!(shared.read_input_telemetry().peak, [0.0, 0.0]);
}

#[test]
fn voice_rack_bus_sanitizes_nan_cutoff_to_open_and_enforces_spot_bounds() {
    use crate::audio::voices::Voice;
    use cadence_core::rack::RackParam;

    let (min_cut, max_cut) = RackParam::Cutoff.range();
    assert_eq!(min_cut, 30.0);
    assert_eq!(max_cut, 20_000.0);

    let mut voice = Voice::new_inactive(48_000.0);
    assert!(voice.rack_filter.is_open());
    voice.snap_rack_bus(1.0, 0.0, f32::NAN, 0.0, 48_000.0);
    assert!(voice.rack_filter.is_open());
    voice.snap_rack_bus(1.0, 0.0, 5.0, 0.0, 48_000.0);
    assert!(!voice.rack_filter.is_open());
    voice.set_rack_bus_targets(1.0, 0.0, f32::NAN, 0.0);
    for _ in 0..9600 {
        voice.rack_filter.process([0.0; 2]);
    }
    assert!(voice.rack_filter.is_open());
}

#[test]
fn preview_sample_spec_enforces_module_param_bounds_and_sanitizes_nan() {
    use crate::audio::runtime::build_preview_sample_zone;
    use cadence_core::rack::{ModuleKind, SampleLoopMode};
    use cadence_core::sampler::SamplePreview;
    use std::sync::Arc;

    let sample = synthetic_sample(256, 48_000, 440.0);

    // Out-of-range finite values clamp strictly to ModuleParam SPOT bounds.
    let mut clamped_spec = SamplePreview::full(Arc::clone(&sample));
    clamped_spec.coarse_semitones = 120;
    clamped_spec.fine_cents = 500.0;
    clamped_spec.loop_mode = SampleLoopMode::Forward;
    clamped_spec.loop_xfade_ms = 250.0;
    clamped_spec.level = 2.0;
    clamped_spec.anti_alias = false;
    let clamped_zone = build_preview_sample_zone(&clamped_spec);
    let ModuleKind::Sampler(smp) = &clamped_zone.modules[0].kind else {
        panic!("expected Sampler module in preview zone");
    };
    assert_eq!(smp.coarse_semitones, 48);
    assert_eq!(smp.fine_cents, 100.0);
    assert_eq!(smp.loop_xfade_ms, 100.0);
    assert_eq!(smp.level, 1.0);
    assert!(!smp.one_shot && !smp.anti_alias);

    // Non-finite inputs sanitize to clean defaults (0.0 for fine/xfade, 1.0 for level).
    let mut nan_spec = SamplePreview::full(Arc::clone(&sample));
    nan_spec.fine_cents = f32::NAN;
    nan_spec.loop_xfade_ms = f32::NAN;
    nan_spec.level = f32::NAN;
    let nan_zone = build_preview_sample_zone(&nan_spec);
    let ModuleKind::Sampler(nan_smp) = &nan_zone.modules[0].kind else {
        panic!("expected Sampler module in preview zone");
    };
    assert_eq!(nan_smp.fine_cents, 0.0);
    assert_eq!(nan_smp.loop_xfade_ms, 0.0);
    assert_eq!(nan_smp.level, 1.0);
    assert!(nan_smp.one_shot && nan_smp.anti_alias);
}

#[test]
fn atomic_stream_error_codes_synthesize_diagnostics_without_rt_mutex() {
    use cadence_core::runtime::AudioErrorCode;

    let shared = Shared::new_arc();
    assert_eq!(shared.last_error(), None);
    assert_eq!(shared.input_last_error(), None);

    // Output RT error callback stores only the atomic error code; control thread synthesizes text.
    shared
        .output
        .error_code
        .store(AudioErrorCode::DeviceUnavailable as u8, Ordering::Release);
    assert_eq!(
        shared.last_error().as_deref(),
        AudioErrorCode::DeviceUnavailable.message()
    );

    // Input RT error callback stores only the atomic error code; control thread synthesizes text.
    shared
        .input
        .error_code
        .store(AudioErrorCode::DeviceUnavailable as u8, Ordering::Release);
    assert_eq!(
        shared.input_last_error().as_deref(),
        Some("Audio input device disconnected or unavailable")
    );
    shared
        .input
        .error_code
        .store(AudioErrorCode::BackendError as u8, Ordering::Release);
    assert_eq!(
        shared.input_last_error().as_deref(),
        Some("OS audio input backend stream error")
    );

    // Explicit off-RT control-thread errors take precedence over synthesized messages.
    shared.set_input_last_error(Some("custom open failure".into()));
    assert_eq!(
        shared.input_last_error().as_deref(),
        Some("custom open failure")
    );

    // Resetting clears the atomic error code cleanly.
    shared.set_input_last_error(None);
    shared.reset_input_stream_state();
    assert_eq!(shared.input_last_error(), None);
}

#[test]
fn rack_zone_mute_and_solo_isolate_kit_voices_and_release_ringing_notes() {
    use cadence_core::material::{Lane, Node, NodeBody, Placement, Project};
    use cadence_core::mixer::Rack;
    use cadence_core::music::NoteEvent;
    use cadence_core::rack::RackPatch;

    let mut base = Project::empty();
    base.bars = cadence_core::domain::BarCount::new(1).unwrap();
    base.racks
        .push(Rack::voice(1, "Kit", RackPatch::default_synth_kit()));
    // BD (MIDI 36) on step 0, SD (MIDI 37) on step 4.
    base.nodes.push(Node::named(
        10,
        "Pattern",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                NoteEvent::midi(0, 36)
                    .with_velocity(Velocity::new(0.9).unwrap())
                    .with_gate(NoteGate::new(0.5).unwrap()),
                NoteEvent::midi(4, 37)
                    .with_velocity(Velocity::new(0.9).unwrap())
                    .with_gate(NoteGate::new(0.5).unwrap()),
            ],
        },
    ));
    let mut lane = Lane::new(20, "Drums", 1);
    lane.placements.push(Placement::new(30, 10, 0, 16));
    base.lanes.push(lane);

    let peak_of = |proj: &Project| -> f32 {
        let score = proj.compile().unwrap();
        let (rep, _) =
            render_schedule_pcm(&[(0, &score)], 0, 16, SampleBank::default(), 24_000).unwrap();
        rep.output.peak[0].max(rep.output.peak[1]) as f32
    };

    // Baseline: both BD and SD sound loudly.
    assert!(peak_of(&base) > 0.1);

    // Mute both BD and SD zones -> complete silence.
    let mut both_muted = base.clone();
    both_muted.racks[0].voice_patch_mut().unwrap().zones[0].muted = true; // BD
    both_muted.racks[0].voice_patch_mut().unwrap().zones[1].muted = true; // SD
    assert!(
        peak_of(&both_muted) < 1e-5,
        "muting all triggered zones must yield silence"
    );

    // Solo BD even while BD is muted -> solo overrides mute and silences SD!
    let mut solo_bd = both_muted.clone();
    solo_bd.racks[0].voice_patch_mut().unwrap().zones[0].solo = true;
    assert!(
        peak_of(&solo_bd) > 0.1,
        "zone solo must override zone mute and play the soloed pad"
    );

    // Solo CH (zone 2, never triggered in pattern) -> silences both BD and SD.
    let mut solo_ch = base.clone();
    solo_ch.racks[0].voice_patch_mut().unwrap().zones[2].solo = true;
    assert!(
        peak_of(&solo_ch) < 1e-5,
        "soloing an untriggered zone must silence non-soloed sibling zones"
    );
}

#[test]
fn shared_rack_meter_clears_removed_modulators_and_preserves_signed_outputs() {
    use super::shared::SharedRackMeter;
    use cadence_core::runtime::RackModOutput;
    let shared = SharedRackMeter::new();
    let meter = RackMeter {
        rack: RackRef::Rack(91),
        modulators: std::array::from_fn(|index| RackModOutput::new(100 + index as u16, -0.75)),
        ..Default::default()
    };
    crate::test_heap::assert_no_heap_operations(|| {
        shared.write(meter);
        assert_eq!(shared.read(), Some(meter));
        let mut next = RackMeter::default();
        next.modulators[0] = RackModOutput::new(100, 0.);
        shared.write(next);
        assert_eq!(shared.read(), Some(next));
    });
    let snapshot = AudioSnapshot {
        rack_meters: vec![shared.read().unwrap()],
        ..Default::default()
    };
    assert_eq!(snapshot.rack_mod_output(RackRef::Master, 100), Some(0.));
    assert_eq!(snapshot.rack_mod_output(RackRef::Master, 101), None);
    assert_eq!(snapshot.rack_mod_output(RackRef::Rack(91), 100), None);
    assert!(RackModOutput::new(0, 0.5).is_none());
    assert!(RackModOutput::new(3, f32::NAN).is_none());
}

#[test]
fn queued_sub_step_follows_rack_identity_across_a_live_score_reorder_or_removal() {
    let mut initial = rack_project(
        16,
        vec![note(0, 1).with_offset(0.5)],
        RackPatch::default_synth(),
    );
    initial
        .racks
        .push(Rack::voice(2, "Other", RackPatch::default_synth()));
    for remove in [false, true] {
        let shared = Shared::new_arc();
        shared.playing.store(true, Ordering::Release);
        let mut engine = Engine::new(initial.compile().unwrap(), Vec::new(), 16000, shared);
        engine.render_block(&mut [[0.; 2]; 64]);
        let mut next = initial.clone();
        if remove {
            next.racks.remove(0);
            next.lanes.clear();
        } else {
            next.racks.swap(0, 1);
        }
        engine.publish_score_update(next.compile().unwrap(), None);
        let mut out = vec![[0.; 2]; 1200];
        crate::test_heap::assert_no_heap_operations(|| {
            engine.poll_controls();
            engine.render_block(&mut out);
        });
        assert!(!engine.voices().iter().any(|v| v.active && v.track_id == 2));
        assert_eq!(
            engine.voices().iter().any(|v| v.active && v.track_id == 1),
            !remove
        );
    }
}

#[test]
fn replay_starts_with_the_active_segments_controls() {
    let project = rack_project(16, all_notes(16, 1), RackPatch::default_synth());
    let current = project.compile().unwrap();
    let mut old = project.clone();
    old.master.out.gain = 0.;
    let old = old.compile().unwrap();
    let (_, expected) = render_schedule_f32(&[(4, &current)], 4, 4, Vec::new(), 16000).unwrap();
    for schedule in [
        vec![(0, &old), (4, &current)],
        vec![(0, &old), (2, &old), (2, &current)],
    ] {
        let (_, actual) = render_schedule_f32(&schedule, 4, 4, Vec::new(), 16000).unwrap();
        let first_difference = actual.iter().zip(&expected).position(|(a, b)| a != b);
        assert_eq!(first_difference, None);
    }
}

#[test]
fn replay_short_span_excludes_future_segments_from_duration_and_publication() {
    let project = rack_project(16, all_notes(16, 1), RackPatch::default_synth());
    let first = project.compile().unwrap();
    let mut changed = project;
    changed.bpm = cadence_core::domain::Bpm::new(180.).unwrap();
    let future = changed.compile().unwrap();
    let expected = render_schedule_measure(&[(0, &first)], 0, 4, Vec::new(), 16000).unwrap();
    let actual = render_schedule_measure(
        &[(0, &first), (8, &future), (12, &first)],
        0,
        4,
        Vec::new(),
        16000,
    )
    .unwrap();
    assert_eq!(expected, actual);
}

#[test]
fn replay_matches_live_playback_with_sub_steps_metered_modulation_and_a_tempo_change() {
    use cadence_core::mixer::{RackModLink, RackModTarget, RackModulator};
    let mut project = rack_project(
        4,
        vec![
            note(0, 1),
            note(1, 4).with_offset(0.6),
            note(2, 6),
            note(3, 2).with_offset(0.21),
        ],
        RackPatch::default_synth(),
    );
    let voice = &mut project.racks[0];
    voice.modulators.push(RackModulator::env(1, "Accent"));
    voice.mod_links.push(RackModLink::new(
        1,
        1,
        RackModTarget::Out {
            param: OutParam::Pan,
        },
        0.3,
    ));
    let intro = project.compile().unwrap();
    project.bpm = cadence_core::domain::Bpm::new(160.).unwrap();
    project.racks[0].out.gain = 0.7;
    let next = project.compile().unwrap();
    let rate = 16_000;
    let (_, expected) = render_schedule_segments_f32(
        &[(0, &intro), (2, &next)],
        vec![Vec::new(), Vec::new()],
        0,
        4,
        rate,
    )
    .unwrap();
    let transition = 4000;
    assert_eq!(expected.len(), 7000);
    assert!(expected.iter().any(|frame| frame[0].abs() > 0.01));
    for block in [1, 7, 31, 64, 127, 256, 511] {
        let shared = Shared::new_arc();
        shared.playing.store(true, Ordering::Release);
        let mut engine = Engine::new(intro.clone(), Vec::new(), rate, shared);
        let mut actual = vec![[0.; 2]; expected.len()];
        let render = |engine: &mut Engine, frames: &mut [[f32; 2]]| {
            crate::test_heap::assert_no_heap_operations(|| {
                for chunk in frames.chunks_mut(block) {
                    engine.poll_controls();
                    engine.render_block(chunk);
                }
            });
        };
        render(&mut engine, &mut actual[..transition]);
        engine.publish_score_update(next.clone(), Some(Vec::new()));
        render(&mut engine, &mut actual[transition..]);
        let difference = actual.iter().zip(&expected).position(|(a, b)| a != b);
        assert_eq!(difference, None, "frame mismatch at callback size {block}");
    }
}

mod automation;
mod layers;
mod rack_filter;
mod recording;
mod render_latency;
