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
        pool.trigger_rack_audition(&ctx, 0, midi, velocity, 1)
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
            assert!(rt.audition_rack(1, 60, 0.95));
        } else {
            assert!(rt.live_note_on_rack(1, 60, 0.95, true, Some(1)));
        }
        wait_until(|| rt.snapshot().peak > 0.01);
    }
}
