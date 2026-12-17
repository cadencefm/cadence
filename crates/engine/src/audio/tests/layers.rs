use super::*;
use crate::audio::shared::{AuditionKind, AuditionRequest};
use crate::audio::voice_pool::{LiveNote, VoicePool, ZoneTriggerCtx};
use crate::mix_engine::tests::assert_no_heap_operations;
use cadence_core::rack::MAX_ZONES;

fn layers(count: usize) -> RackPatch {
    let mut patch = RackPatch::default_synth();
    let template = patch.zones[0].clone();
    patch.zones = (1..=count)
        .map(|id| RackZone {
            id: id as u16,
            name: format!("Layer {id}"),
            ..template.clone()
        })
        .collect();
    patch
}

fn active(pool: &VoicePool) -> Vec<u16> {
    let mut ids: Vec<_> = pool
        .voices()
        .iter()
        .filter(|v| v.active && !v.is_releasing())
        .map(|v| v.zone_id)
        .collect();
    ids.sort_unstable();
    ids
}

fn key(midi: u8, velocity: f32) -> LiveNote {
    LiveNote {
        track_idx: 0,
        track_id: 1,
        midi,
        velocity,
    }
}

fn verify_paths(patch: RackPatch, midi: u8, velocity: f32, expected: &[u16]) {
    let note = NoteEvent::midi(0, midi).with_velocity(Velocity::new(velocity).unwrap());
    let score = rack_project(16, vec![note], patch.clone())
        .compile()
        .unwrap();
    let samples = Vec::new();
    let ctx = ZoneTriggerCtx {
        project: &score,
        samples: &samples,
        sample_rate: 48000.,
        bpm: score.bpm,
        rendered_frames: 0,
        position: 0.,
    };
    let request = AuditionRequest {
        kind: AuditionKind::Rack {
            samples: Vec::new(),
            patch,
            compiled_zones: score.racks[0].compiled_zones.clone(),
            midi,
            velocity,
        },
        sequence: 1,
        project_generation: 0,
        audition_generation: 1,
    };
    let verify = |path: &str, trigger: &dyn Fn(&mut VoicePool)| {
        let mut pool = VoicePool::new(ctx.sample_rate);
        assert_no_heap_operations(|| trigger(&mut pool));
        assert_eq!(
            active(&pool),
            expected,
            "{path} at key {midi}, velocity {velocity}"
        );
    };
    verify("score", &|pool| {
        pool.trigger_score_event(&ctx, &score.events()[0], &[], 1, 0.)
    });
    verify("one-shot", &|pool| {
        pool.trigger_live_oneshot(&ctx, 0, midi, velocity, 1)
    });
    verify("jam", &|pool| {
        pool.handle_live_note_on(&ctx, key(midi, velocity), 1)
    });
    verify("cue", &|pool| {
        pool.trigger_rack_audition(&ctx, 0, RackAudition::Note, midi, velocity, 1)
    });
    verify("preset", &|pool| pool.trigger_audition(&ctx, &request, 1));
}

#[test]
fn accepted_layers_are_reachable_in_every_note_path() {
    let ids: Vec<_> = (1..=MAX_ZONES as u16).collect();
    verify_paths(layers(MAX_ZONES), 60, 1., &ids);
    assert!(layers(MAX_ZONES + 1).validate().is_err());
    let mut patch = layers(MAX_ZONES);
    for zone in &mut patch.zones {
        if zone.id < 30 {
            zone.low_midi = zone.id as u8;
            zone.high_midi = zone.low_midi;
            zone.root_midi = zone.low_midi;
        } else if zone.id == 30 {
            zone.high_vel = 0.95;
        } else {
            zone.low_vel = 0.95;
        }
    }
    patch.zones[30].muted = true;
    verify_paths(patch.clone(), 60, 1., &[32]);
    verify_paths(patch.clone(), 60, 0.95, &[32]);
    verify_paths(patch.clone(), 60, 0.8, &[30]);
    patch.zones[30].solo = true;
    verify_paths(patch.clone(), 60, 1., &[31]);
    verify_paths(patch, 60, 0.8, &[]);
}

#[test]
fn every_mono_layer_returns_to_the_previous_held_key() {
    let mut patch = layers(MAX_ZONES);
    for zone in &mut patch.zones {
        zone.voice.voice_mode = VoiceMode::Mono;
    }
    let score = rack_project(16, vec![], patch).compile().unwrap();
    let samples = Vec::new();
    let ctx = ZoneTriggerCtx {
        project: &score,
        samples: &samples,
        sample_rate: 48000.,
        bpm: score.bpm,
        rendered_frames: 0,
        position: 0.,
    };
    let mut pool = VoicePool::new(ctx.sample_rate);
    assert_no_heap_operations(|| {
        pool.handle_live_note_on(&ctx, key(60, 1.), 1);
        pool.handle_live_note_on(&ctx, key(62, 1.), 2);
        pool.handle_live_note_off(&ctx, key(62, 0.), &mut 3);
    });
    assert_eq!(
        pool.voices()
            .iter()
            .filter(|v| v.active && v.live_key == Some(60))
            .count(),
        MAX_ZONES
    );
}

#[test]
fn an_audible_last_sampler_layer_is_independent_of_storage_order() {
    let mut patch = RackPatch::default_sampler();
    patch.panel_pins.clear();
    patch.zones = (1..=9)
        .map(|id| {
            let mut zone = RackZone::blank_sample(id, format!("Sample {id}"));
            let ModuleKind::Sampler(sample) = &mut zone.modules[0].kind else {
                unreachable!()
            };
            sample.path = Some("./hit.wav".into());
            sample.level = if id == 9 { 1. } else { 0. };
            zone
        })
        .collect();
    let mut sample = synthetic_sample(256, 48_000, 0.);
    Arc::get_mut(&mut sample).unwrap().left[0] = 0.5;
    let render = |patch: RackPatch| {
        let bank = (1..=9)
            .map(|id| (module_sample_key(1, id, 1), Arc::clone(&sample)))
            .collect();
        let event = NoteEvent::midi(0, 60).with_velocity(Velocity::new(1.).unwrap());
        let score = rack_project(16, vec![event], patch).compile().unwrap();
        render_schedule_f32(&[(0, &score)], 0, 1, bank, 48_000)
            .unwrap()
            .1
    };
    let a = render(patch.clone());
    patch.zones.reverse();
    let b = render(patch);
    assert!(
        a[0][0] > 0.35 && a == b,
        "first frames {:?} vs {:?}",
        a[0],
        b[0]
    );
}

#[test]
fn choke_groups_on_late_layers_retire_only_the_previous_hit() {
    let mut patch = layers(MAX_ZONES);
    for zone in &mut patch.zones {
        if zone.id == 1 || usize::from(zone.id) == MAX_ZONES {
            zone.choke_group = Some(cadence_core::rack::MAX_CHOKE_GROUPS);
        }
        if zone.id == 1 {
            zone.high_midi = 60;
        }
    }
    let score = rack_project(16, vec![], patch).compile().unwrap();
    let samples = Vec::new();
    let ctx = ZoneTriggerCtx {
        project: &score,
        samples: &samples,
        sample_rate: 48000.,
        bpm: score.bpm,
        rendered_frames: 0,
        position: 0.,
    };
    let mut pool = VoicePool::new(ctx.sample_rate);
    assert_no_heap_operations(|| {
        pool.handle_live_note_on(&ctx, key(60, 1.), 1);
        pool.handle_live_note_on(&ctx, key(61, 1.), 2);
    });
    let held = |key| {
        pool.voices()
            .iter()
            .filter(|v| v.active && v.live_key == Some(key))
            .count()
    };
    assert_eq!(held(60), MAX_ZONES - 2);
    assert_eq!(held(61), MAX_ZONES - 1);
}

#[test]
fn full_rack_attacks_and_sustains_without_callback_allocation() {
    const RATE: u32 = 48_000;
    const FRAMES: usize = 64;
    for count in [1, 8, MAX_ZONES] {
        let hit = NoteEvent::midi(0, 60).with_gate(NoteGate::new(8.).unwrap());
        let score = rack_project(16, vec![hit], layers(count))
            .compile()
            .unwrap();
        let shared = Shared::new_arc();
        shared.playing.store(true, Ordering::Release);
        let mut engine = Engine::new(score, vec![], RATE, shared);
        let mut output = [[0.0; 2]; FRAMES];
        let mut timings = [Duration::ZERO; 128];
        for elapsed in &mut timings {
            let start = Instant::now();
            assert_no_heap_operations(|| engine.render_block(&mut output));
            *elapsed = start.elapsed();
            assert!(output.iter().flatten().all(|v| v.is_finite()));
        }
        assert_eq!(engine.voices().iter().filter(|v| v.active).count(), count);
        let attack = timings[0];
        timings[1..].sort_unstable();
        eprintln!("{count} layers, {FRAMES} frames at {RATE} Hz, attack {attack:?}, sustain median {:?}, p95 {:?}",timings[64],timings[121]);
    }
}

#[test]
fn public_note_paths_preserve_the_velocity_split() {
    let mut patch = layers(1);
    patch.zones[0].low_vel = 0.95;
    let score = rack_project(16, vec![], patch).compile().unwrap();
    for audition in [true, false] {
        let rt = AudioRuntime::start_with_samples(score.clone(), vec![], true).unwrap();
        if audition {
            assert!(rt.audition_rack(1, RackAudition::Note, 60, 0.95));
        } else {
            assert!(rt.live_note_on_rack(1, 60, 0.95, true, Some(1)));
        }
        wait_until(|| rt.snapshot().peak > 0.01);
    }
}

#[test]
fn cue_jam_and_midi_hits_excite_the_sampler_at_the_written_velocity() {
    let mut patch = RackPatch::default_sampler();
    patch.panel_pins.clear();
    patch.zones = vec![RackZone::blank_sample(1, "Pulse")];
    sampler_mut(&mut patch).path = Some("./hit.wav".into());
    let mut sample = synthetic_sample(256, 48_000, 0.);
    Arc::get_mut(&mut sample).unwrap().left[0] = 0.5;
    let bank = vec![(module_sample_key(1, 1, 1), sample)];
    for velocity in [
        0.85,
        1.0,
        Velocity::from_midi_u7(1).as_f32(),
        Velocity::from_midi_u7(96).as_f32(),
    ] {
        let note = NoteEvent::midi(0, 60).with_velocity(Velocity::new(velocity).unwrap());
        let score = rack_project(16, vec![note], patch.clone())
            .compile()
            .unwrap();
        let expected = render_schedule_f32(&[(0, &score)], 0, 1, bank.clone(), 48_000)
            .unwrap()
            .1;
        assert!(expected[0][0] > 0.);
        for action in [
            KeyAction::Cue(RackAudition::Note),
            KeyAction::Hit,
            KeyAction::Press,
        ] {
            let shared = Shared::new_arc();
            let mut engine = Engine::new(score.clone(), bank.clone(), 48_000, Arc::clone(&shared));
            assert!(shared.push_note(action, 1, 60, velocity, None));
            let mut frames = [[0.; 2]; 64];
            assert_no_heap_operations(|| {
                engine.poll_controls();
                engine.render_block(&mut frames);
            });
            assert_eq!(frames[0], expected[0], "{action:?} at {velocity}");
        }
    }
}

#[test]
fn inspecting_a_mono_zone_does_not_choke_or_retarget_a_held_note() {
    let mut patch = layers(1);
    patch.zones[0].voice.voice_mode = VoiceMode::Mono;
    patch.zones[0].choke_group = Some(1);
    let score = rack_project(16, vec![], patch).compile().unwrap();
    let shared = Shared::new_arc();
    let mut engine = Engine::new(score, Vec::new(), 48000, Arc::clone(&shared));
    let cue = |zone| KeyAction::Cue(RackAudition::Zone(std::num::NonZeroU16::new(zone).unwrap()));
    assert!(shared.push_note(KeyAction::Press, 1, 64, 1., None));
    engine.poll_controls();
    assert!(shared.push_note(cue(1), 1, 60, 0.85, None));
    assert_no_heap_operations(|| engine.poll_controls());
    let held = |e: &Engine| {
        e.voices()
            .iter()
            .any(|v| v.active && v.live_key == Some(64) && !v.is_releasing())
    };
    assert!(held(&engine));
    assert!(shared.audition_active());
    assert!(shared.push_note(cue(2), 1, 60, 0.85, None));
    engine.poll_controls();
    assert!(!shared.audition_active());
    assert!(held(&engine));
}

#[test]
fn file_and_slice_previews_apply_the_requested_level_once() {
    use crate::audio::runtime::build_preview_sample_zone;
    use crate::audio::voice_pool::VoiceBlockOut;
    use cadence_core::rack::compile_zone_graph;
    use cadence_core::sampler::SamplePreview;
    let mut sample = synthetic_sample(512, 48_000, 0.);
    let data = Arc::get_mut(&mut sample).unwrap();
    data.left[0] = 0.5;
    data.left[256] = 0.5;
    let score = Project::empty().compile().unwrap();
    let bank = Vec::new();
    let ctx = ZoneTriggerCtx {
        project: &score,
        samples: &bank,
        sample_rate: 48_000.,
        bpm: score.bpm,
        rendered_frames: 0,
        position: 0.,
    };
    let mut pool = VoicePool::new(ctx.sample_rate);
    let mut block = VoiceBlockOut::new_boxed();
    let full = SamplePreview::full(sample.clone());
    let mut slice = SamplePreview::region(sample.clone(), 256, 512);
    slice.level = 0.5;
    for spec in [full, slice] {
        let zone = build_preview_sample_zone(&spec);
        let graph = compile_zone_graph(&zone).unwrap();
        let request = AuditionRequest {
            kind: AuditionKind::Sample {
                sample: sample.clone(),
                zone,
                graph,
            },
            sequence: 1,
            project_generation: 0,
            audition_generation: 1,
        };
        assert_no_heap_operations(|| {
            pool.trigger_audition(&ctx, &request, 1);
            pool.render_block(&bank, Some(&request.kind), 64, 0, &mut block, None);
        });
        let expected = 0.5 * spec.level * std::f32::consts::FRAC_1_SQRT_2;
        for channel in block.preview[0] {
            assert!(
                (channel - expected).abs() < 0.001,
                "{channel} vs {expected}"
            );
        }
    }
}

#[test]
fn preset_audition_uses_its_own_bank_for_every_matching_layer() {
    use crate::audio::voice_pool::VoiceBlockOut;
    use cadence_core::rack::compile_zone_graph;
    let mut patch = RackPatch::default_sampler();
    patch.panel_pins.clear();
    patch.zones = vec![
        RackZone::blank_sample(1, "Left"),
        RackZone::blank_sample(2, "Right"),
    ];
    let mut samples = Vec::new();
    for zone in &mut patch.zones {
        let ModuleKind::Sampler(sampler) = &mut zone.modules[0].kind else {
            unreachable!()
        };
        sampler.path = Some(format!("{}.wav", zone.name));
        zone.pan = if zone.id == 1 { -1. } else { 1. };
        let mut sample = synthetic_sample(256, 48_000, 0.);
        Arc::get_mut(&mut sample).unwrap().left[0] = if zone.id == 1 { 0.5 } else { 0.25 };
        samples.push((module_sample_key(0, zone.id, 1), sample));
    }
    let compiled_zones = patch
        .zones
        .iter()
        .map(|zone| compile_zone_graph(zone).unwrap())
        .collect();
    let request = AuditionRequest {
        kind: AuditionKind::Rack {
            patch,
            compiled_zones,
            samples,
            midi: 60,
            velocity: 1.,
        },
        sequence: 1,
        project_generation: 0,
        audition_generation: 1,
    };
    let score = Project::empty().compile().unwrap();
    let bank = vec![(module_sample_key(0, 1, 1), synthetic_sample(256, 48000, 0.))];
    let ctx = ZoneTriggerCtx {
        project: &score,
        samples: &bank,
        sample_rate: 48000.,
        bpm: score.bpm,
        rendered_frames: 0,
        position: 0.,
    };
    let mut pool = VoicePool::new(ctx.sample_rate);
    let mut block = VoiceBlockOut::new_boxed();
    assert_no_heap_operations(|| {
        pool.trigger_audition(&ctx, &request, 1);
        pool.render_block(&bank, Some(&request.kind), 64, 0, &mut block, None);
    });
    let [left, right] = block.preview[0];
    assert!(
        left > 0.1 && (left - 2. * right).abs() < 1e-5,
        "{left} {right}"
    );
    assert_eq!(block.source_active_mask, 0);
    assert_no_heap_operations(|| pool.stop_audition_voices());
    assert!(!pool.has_active_audition());
}
