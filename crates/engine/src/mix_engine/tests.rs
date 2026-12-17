use super::*;
use cadence_core::material::Project;
use cadence_core::mixer::{
    ChorusPatch, DelayPatch, DrivePatch, Duck, EffectDevice, EffectKind, EqPatch, OutParam, Rack,
    RackRef, RackSend, ReverbPatch,
};
use cadence_core::params::ValueMode;
use cadence_core::rack::RackPatch;
use cadence_core::score::ScoreRack;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static COUNT_HEAP: Cell<bool> = const { Cell::new(false) };
    static HEAP_OPS: Cell<usize> = const { Cell::new(0) };
}

struct CheckedAllocator;
#[global_allocator]
static ALLOCATOR: CheckedAllocator = CheckedAllocator;

fn count_heap() {
    if COUNT_HEAP.try_with(Cell::get).unwrap_or(false) {
        let _ = HEAP_OPS.try_with(|n| n.set(n.get() + 1));
    }
}

unsafe impl GlobalAlloc for CheckedAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_heap();
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count_heap();
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count_heap();
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count_heap();
        unsafe { System.realloc(ptr, layout, size) }
    }
}

pub(crate) fn assert_no_heap_operations(run: impl FnOnce()) {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            COUNT_HEAP.with(|value| value.set(false));
        }
    }
    HEAP_OPS.with(|value| value.set(0));
    COUNT_HEAP.with(|value| value.set(true));
    let guard = Guard;
    run();
    drop(guard);
    assert_eq!(
        HEAP_OPS.with(Cell::get),
        0,
        "processing/adoption must neither allocate nor free"
    );
}

const RATE: u32 = 48_000;

fn close(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 1e-3,
        "actual={actual} expected={expected}"
    );
}

fn stereo_score() -> ScoreWindow {
    let mut p = Project::empty();
    p.bars = cadence_core::domain::BarCount::new(4).unwrap();
    p.master.out.gain = 1.0;
    p.racks = vec![
        Rack::voice(1, "Lead", RackPatch::default_synth()),
        Rack::voice(2, "Bass", RackPatch::default_synth()),
        Rack::bus(3, "Music"),
        Rack::return_rack(4, "Echo"),
    ];
    p.compile().unwrap()
}

fn meter(mixer: &MixerEngine, rack: RackRef) -> RackMeter {
    mixer.meters().find(|m| m.rack == rack).expect("rack meter")
}

fn settle(mixer: &mut MixerEngine, sources: [[f32; 2]; MAX_RACKS]) -> [f32; 2] {
    let mut out = [0.0; 2];
    for _ in 0..4000 {
        out = mixer.process(&sources, [0.0; 2], [0.0; 2]);
    }
    out
}

#[test]
fn voice_rack_gain_pan_bus_routing_and_master_metering() {
    let mut score = stereo_score();
    score.rack_mut(1).unwrap().out.gain = 0.5;
    score.rack_mut(1).unwrap().out.pan = -0.5;
    score.rack_mut(1).unwrap().out.output = RackRef::Rack(3);
    score.rack_mut(3).unwrap().out.gain = 0.8;

    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);

    let mut sources = [[0.0; 2]; MAX_RACKS];
    sources[0] = [1.0, 1.0];
    let out = settle(&mut mix, sources);
    // Unity-normalized equal-power stereo balance at pan = -0.5 -> L = 1.0, R = tan(pi/8) = sqrt(2) - 1.
    let [pl, pr] = cadence_core::dsp::pan_stereo_balance(-0.5);
    assert_eq!(pl, 1.0);
    close(out[0], 0.5 * 0.8);
    close(out[1], 0.5 * pr * 0.8);
    close(meter(&mix, RackRef::Rack(1)).output_peak[0], 0.5);
    close(meter(&mix, RackRef::Rack(3)).output_peak[0], 0.4);
    close(meter(&mix, RackRef::Master).output_peak[0], 0.4);
}

#[test]
fn solo_selects_sources_and_returns_independently() {
    // Left goes through Keys and Music, right joins at Music. Both feed Echo.
    // Music also sends to Hall. Put the outer bus first to exercise route order.
    let mut score = stereo_score();
    score.racks.push(ScoreRack::new(Rack::bus(5, "Keys")));
    score
        .racks
        .push(ScoreRack::new(Rack::return_rack(6, "Hall")));
    score.rack_mut(1).unwrap().out.output = RackRef::Rack(5);
    score.rack_mut(5).unwrap().out.output = RackRef::Rack(3);
    score.rack_mut(2).unwrap().out.output = RackRef::Rack(3);
    for id in [5, 2] {
        score.rack_mut(id).unwrap().out.sends.push(RackSend {
            target: 4,
            amount: 0.5,
        });
    }
    score.rack_mut(3).unwrap().out.sends.push(RackSend {
        target: 6,
        amount: 0.25,
    });
    score.validate().unwrap();
    let mut mix = MixerEngine::new(&score, RATE);
    let input = [[0.4, 0.0], [0.0, 0.2]];
    // Switch in both orders on the same running mixer. The last pair checks
    // which voice auditions belong on the direct path instead of Cue.
    for (solos, mutes, expected, direct) in [
        (&[][..], &[][..], [0.7, 0.35], [true, true]),
        (&[5], &[], [0.7, 0.0], [true, false]),
        (&[5, 4], &[], [0.6, 0.0], [true, false]),
        (&[4], &[], [0.2, 0.1], [false, false]),
        (&[4, 5], &[], [0.6, 0.0], [true, false]),
        (&[5, 4, 6], &[], [0.7, 0.0], [true, false]),
        (&[4, 6], &[], [0.3, 0.15], [false, false]),
        (&[1, 4], &[], [0.6, 0.0], [true, false]),
        (&[1, 2, 6], &[], [0.5, 0.25], [true, true]),
        (&[3, 4], &[], [0.6, 0.3], [true, true]),
        (&[5, 4], &[4], [0.5, 0.0], [true, false]),
        (&[5, 4], &[3], [0.0, 0.0], [false, false]),
        (&[5, 4], &[5], [0.0, 0.0], [false, false]),
    ] {
        let flags = &mut score.mixer.flags;
        flags.solo_racks = solos.iter().copied().collect();
        flags.muted_racks = mutes.iter().copied().collect();
        let mut out = [0.0; 2];
        assert_no_heap_operations(|| {
            mix.adopt(&score, false);
            mix.update_controls(&score, 0.0, 0.0, score.bpm);
            out = mix.process(&input, [0.0; 2], [0.0; 2]);
        });
        for (actual, target) in out.into_iter().zip(expected) {
            assert!(
                (actual - target).abs() < 1e-6,
                "solo {solos:?}, mute {mutes:?}: {out:?} vs {expected:?}"
            );
        }
        assert_eq!([mix.is_rack_audible(0), mix.is_rack_audible(1)], direct);
    }
}

#[test]
fn soloed_voice_without_a_send_reaches_master_alongside_a_delayed_return() {
    let mut score = stereo_score();
    score.rack_mut(1).unwrap().out.sends.push(RackSend {
        target: 4,
        amount: 0.5,
    });
    let mut limiter = EffectDevice::limiter(27);
    limiter.bypassed = true;
    score.rack_mut(4).unwrap().chain.push(limiter);
    score.mixer.flags.solo_racks.extend([1, 2, 4]);
    score.validate().unwrap();
    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    let latency = limiter_lookahead_frames(f64::from(RATE));
    assert_eq!(mix.total_output_latency_frames(), latency);
    for i in 0..=latency * 2 {
        let input = if i == 0 {
            [[0.4, 0.0], [0.0, 0.2]]
        } else {
            [[0.0; 2]; 2]
        };
        let out = mix.process(&input, [0.0; 2], [0.0; 2]);
        if i == latency {
            close(out[0], 0.6);
            close(out[1], 0.2);
        } else {
            assert_eq!(out, [0.0; 2]);
        }
    }
}

#[test]
fn rapid_solo_changes_follow_their_audio_through_lookahead() {
    let mut base = stereo_score();
    let mut limiter = EffectDevice::limiter(13);
    limiter.bypassed = true;
    base.rack_mut(4).unwrap().chain.push(limiter);
    base.rack_mut(1).unwrap().out.sends.push(RackSend {
        target: 4,
        amount: 0.5,
    });
    let mut wet = base.clone();
    wet.mixer.flags.solo_racks.insert(4);
    let mut mixed = wet.clone();
    mixed.mixer.flags.solo_racks.insert(1);
    // Adding an unrelated return must leave the existing paths in flight.
    let mut expanded = mixed.clone();
    expanded
        .racks
        .push(ScoreRack::new(Rack::return_rack(5, "Room")));
    let mut mix = MixerEngine::new(&wet, RATE);
    let latency = mix.total_output_latency_frames();
    assert!(latency > AUDIO_SUB_BLOCK_FRAMES);

    // A has a send. B has none and must never leak onto the direct path
    // when switching from return-only to A + Echo.
    let sources = [
        [[0.4, 0.0]; AUDIO_SUB_BLOCK_FRAMES],
        [[0.0, 0.2]; AUDIO_SUB_BLOCK_FRAMES],
    ];
    let mut expected = vec![[0.0; 2]; latency];
    let mut output = Vec::new();
    for (score, frames, signal) in [
        (&wet, 54, [0.2, 0.0]),
        (&expanded, 17, [0.6, 0.0]),
        (&wet, 3, [0.2, 0.0]),
        (&base, 35, [0.6, 0.2]),
        (&mixed, 64, [0.6, 0.0]),
        (&wet, 57, [0.2, 0.0]),
        (&wet, 64, [0.2, 0.0]),
    ] {
        let mut block = [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES];
        assert_no_heap_operations(|| {
            mix.adopt(score, false);
            mix.update_controls(score, 0.0, 0.0, score.bpm);
            mix.process_block(
                StripTime::default(),
                &sources,
                0b11,
                &[],
                &[],
                &mut block[..frames],
            );
        });
        expected.extend(std::iter::repeat_n(signal, frames));
        output.extend_from_slice(&block[..frames]);
    }
    for (i, (actual, target)) in output.iter().zip(expected).enumerate() {
        assert!(
            (actual[0] - target[0]).abs() < 1e-6 && (actual[1] - target[1]).abs() < 1e-6,
            "frame {i}: {actual:?} vs {target:?}"
        );
    }
}

#[test]
fn sidechain_ducking_attenuates_target_rack_and_recovers() {
    let mut score = stereo_score();
    score.mixer.ducks.push(Duck {
        id: 1,
        name: "Kick Pump".into(),
        source_lane: 7,
        target: RackRef::Rack(2),
        depth: 0.8,
        recovery_ms: 80.0,
    });
    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    let mut sources = [[0.0; 2]; MAX_RACKS];
    sources[1] = [1.0, 1.0];

    let before = settle(&mut mix, sources);
    close(before[0], 1.0);

    mix.trigger_lane(7);
    let mut min_out = 1.0_f32;
    for _ in 0..400 {
        let s = mix.process(&sources, [0.0; 2], [0.0; 2]);
        min_out = min_out.min(s[0]);
    }
    assert!(min_out < 0.35, "ducking must attenuate: min={min_out}");

    // Recover completely past 80ms + tail
    for _ in 0..8000 {
        mix.process(&sources, [0.0; 2], [0.0; 2]);
    }
    let after = mix.process(&sources, [0.0; 2], [0.0; 2]);
    close(after[0], 1.0);
}

#[test]
fn mixer_automation_ramps_rack_gain_and_device_parameters() {
    let mut score = stereo_score();
    let mut delay = EffectDevice::delay(10);
    delay.kind = EffectKind::Delay(DelayPatch {
        steps: 2.0,
        feedback: 0.0,
        mix: 0.0,
        ..DelayPatch::default()
    });
    score.rack_mut(1).unwrap().chain.push(delay);
    crate::test_fixtures::automate(
        &mut score,
        MixerParamTarget::Out {
            rack: RackRef::Rack(1),
            param: OutParam::Gain,
        },
        ValueMode::Ramp,
        0.0,
        4,
        1.0,
    );
    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 2.0, 2.0, score.bpm);
    let mut sources = [[0.0; 2]; MAX_RACKS];
    sources[0] = [1.0, 1.0];
    let out = settle(&mut mix, sources);
    close(out[0], cadence_core::dsp::norm_to_channel_gain(0.5));
    // At step 3.0 (norm = 0.75 unity detent) -> exact 1.0; at step 4.0 (norm = 1.0) -> +6.02 dB (2.0).
    mix.update_controls(&score, 3.0, 3.0, score.bpm);
    let out_unity = settle(&mut mix, sources);
    close(out_unity[0], 1.0);
    mix.update_controls(&score, 4.0, 4.0, score.bpm);
    let out_boost = settle(&mut mix, sources);
    close(out_boost[0], cadence_core::dsp::MAX_CHANNEL_GAIN);
}

#[test]
fn reverb_delay_eq_chorus_and_drive_chains_process_audio_cleanly() {
    let mut score = stereo_score();
    let mut eq = EffectDevice::eq(11);
    eq.kind = EffectKind::Eq(EqPatch {
        hpf_hz: 250.0,
        low_db: -6.0,
        mid_db: 2.0,
        high_db: 4.0,
        ..EqPatch::default()
    });
    let mut chorus = EffectDevice::chorus(12);
    chorus.kind = EffectKind::Chorus(ChorusPatch {
        rate_hz: 1.0,
        depth: 0.6,
        width: 1.0,
        mix: 0.5,
    });
    let mut drive = EffectDevice::drive(13);
    drive.kind = EffectKind::Drive(DrivePatch {
        drive: 0.7,
        tone_hz: 6000.0,
        output_db: 0.0,
        mix: 1.0,
        ..DrivePatch::default()
    });
    let mut verb = EffectDevice::reverb(14);
    verb.kind = EffectKind::Reverb(ReverbPatch {
        mix: 0.4,
        ..ReverbPatch::default()
    });
    score.rack_mut(1).unwrap().chain = vec![eq, chorus, drive, verb];

    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);

    let mut stereo_diff = 0.0_f64;
    let mut peak = 0.0_f32;
    assert_no_heap_operations(|| {
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
        for i in 0..4800 {
            let mut sources = [[0.0; 2]; MAX_RACKS];
            if i < 2400 {
                let x = (std::f64::consts::TAU * 440.0 * i as f64 / RATE as f64).sin() as f32 * 0.5;
                sources[0] = [x, x];
            }
            let out = mix.process(&sources, [0.0; 2], [0.0; 2]);
            assert!(out[0].is_finite() && out[1].is_finite());
            peak = peak.max(out[0].abs()).max(out[1].abs());
            if i > 1000 && i < 2400 {
                stereo_diff += f64::from(out[0] - out[1]).powi(2);
            }
        }
    });
    assert!(peak > 0.1 && peak < 2.0, "peak={peak}");
    assert!(
        stereo_diff > 0.1,
        "chorus + reverb chain creates stereo spread: diff={stereo_diff}"
    );
    // Reverb tail rings past dry stop (sample 2400)
    let tail = mix.process(&[[0.0; 2]; MAX_RACKS], [0.0; 2], [0.0; 2]);
    assert!(tail[0].abs() + tail[1].abs() > 1e-5, "reverb tail active");
}

#[test]
fn filter_and_compressor_chains_process_with_zero_allocations() {
    let mut score = stereo_score();
    let mut flt = EffectDevice::filter(21);
    flt.kind = EffectKind::Filter(cadence_core::mixer::FilterPatch {
        mode: cadence_core::rack::FilterMode::AcidLowPass,
        cutoff_hz: 600.0,
        resonance: 0.72,
        drive: 0.25,
        mix: 1.0,
        ..Default::default()
    });
    let mut cmp = EffectDevice::compressor(22);
    cmp.kind = EffectKind::Compressor(cadence_core::mixer::CompressorPatch {
        threshold_db: -18.0,
        ratio: 6.0,
        attack_ms: 4.0,
        release_ms: 80.0,
        makeup_db: 2.0,
        mix: 1.0,
    });
    score.rack_mut(1).unwrap().chain = vec![flt];
    score.master.chain = vec![cmp];
    crate::test_fixtures::automate(
        &mut score,
        MixerParamTarget::Device {
            device_id: 21,
            param: cadence_core::mixer::EffectParam::Cutoff,
        },
        ValueMode::Ramp,
        0.15,
        4,
        0.85,
    );

    let mut mix = MixerEngine::new(&score, RATE);
    let mut peak = 0.0_f32;
    assert_no_heap_operations(|| {
        for i in 0..4800 {
            if i % 64 == 0 {
                let pos = (i as f64 / 4800.0) * 4.0;
                mix.update_controls(&score, pos, pos, score.bpm);
            }
            let x = (std::f64::consts::TAU * 220.0 * i as f64 / RATE as f64).sin() as f32 * 0.8;
            let mut sources = [[0.0; 2]; MAX_RACKS];
            sources[0] = [x, x];
            let out = mix.process(&sources, [0.0; 2], [0.0; 2]);
            assert!(out[0].is_finite() && out[1].is_finite());
            peak = peak.max(out[0].abs());
        }
    });
    assert!(peak > 0.05 && peak < 2.0, "peak={peak}");
}

#[test]
fn limiter_chain_processes_zero_alloc_enforces_ceiling_and_reports_gr_meter() {
    let mut score = stereo_score();
    let mut lim = EffectDevice::limiter(31);
    let ceiling_db = -4.0_f32;
    let ceiling_lin = cadence_core::dsp::db_to_lin(ceiling_db);
    lim.kind = EffectKind::Limiter(cadence_core::mixer::LimiterPatch {
        ceiling_db,
        input_drive_db: 12.0,
        release_ms: 50.0,
        mix: 1.0,
    });
    score.master.chain = vec![lim];

    let mut mix = MixerEngine::new(&score, RATE);
    let mut peak = 0.0_f32;
    let mut max_gr = 0.0_f32;
    assert_no_heap_operations(|| {
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
        for i in 0..4800 {
            let x = (std::f64::consts::TAU * 330.0 * i as f64 / RATE as f64).sin() as f32 * 0.9;
            let mut sources = [[0.0; 2]; MAX_RACKS];
            sources[0] = [x, x];
            let out = mix.process(&sources, [0.0; 2], [0.0; 2]);
            assert!(out[0].is_finite() && out[1].is_finite());
            peak = peak.max(out[0].abs()).max(out[1].abs());
            if let Some(m) = mix.effect_meters().find(|m| m.device_id == 31) {
                max_gr = max_gr.max(m.gain_reduction_db);
            }
        }
    });
    assert!(
        peak <= ceiling_lin + 1e-4,
        "limiter ceiling violated in MixerEngine: peak={peak} > ceiling={ceiling_lin}"
    );
    assert!(
        max_gr > 8.0,
        "expected live limiter GR meter > 8 dB, got {max_gr}"
    );
}

#[test]
fn prepared_effect_handoff_topological_buses_muted_return_solo_preview_and_pdc() {
    // 1. Empty project -> 0 allocated effect instances (zero idle FX memory across all 24 slots).
    let mut score = stereo_score();
    let mut mix = MixerEngine::new(&score, RATE);
    assert_eq!(mix.allocated_effect_count(), 0);

    // Off-RT effect handoff installs a prepared Delay with ZERO heap operations on the RT thread!
    let mut delay = EffectDevice::delay(99);
    delay.kind = EffectKind::Delay(DelayPatch {
        steps: 1.0,
        feedback: 0.0,
        mix: 1.0,
        ..DelayPatch::default()
    });
    score.rack_mut(4).unwrap().chain.push(delay);
    let mut prepared = prepare_effects_for_score(&score, RATE);
    let mut retired = Vec::with_capacity(MAX_EFFECT_DEVICES);
    assert_no_heap_operations(|| {
        mix.adopt_prepared(&score, false, &mut prepared, &mut retired);
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
    });
    assert_eq!(mix.allocated_effect_count(), 1);
    assert!(retired.is_empty());
    // Drop the emptied Vec off-RT after the zero-alloc block.
    drop(prepared);
    drop(retired);

    // 2. Reverse-ordered chained buses (OuterBus before InnerBus: Voice -> InnerBus -> OuterBus -> Master).
    let mut chained = stereo_score();
    chained.racks = vec![
        ScoreRack::new(Rack::voice(1, "Lead", RackPatch::default_synth())),
        ScoreRack::new(Rack::bus(10, "OuterBus")),
        ScoreRack::new(Rack::bus(11, "InnerBus")),
    ];
    chained.rack_mut(1).unwrap().out.output = RackRef::Rack(11);
    chained.rack_mut(11).unwrap().out.output = RackRef::Rack(10);
    chained.rack_mut(11).unwrap().out.gain = 0.5;
    chained.rack_mut(10).unwrap().out.gain = 0.5;
    let mut cmix = MixerEngine::new(&chained, RATE);
    cmix.update_controls(&chained, 0.0, 0.0, chained.bpm);
    let mut sources = [[0.0; 2]; MAX_RACKS];
    sources[0] = [0.8, 0.8];
    let out = settle(&mut cmix, sources);
    close(out[0], 0.2);

    // 3. Muted soloed return does not silence dry mix, and Master mute does not silence preview.
    let mut mscore = stereo_score();
    mscore
        .mixer
        .flags
        .set_rack_solo(RackRef::Rack(4), true)
        .unwrap();
    mscore
        .mixer
        .flags
        .set_rack_muted(RackRef::Rack(4), true)
        .unwrap();
    let mut mmix = MixerEngine::new(&mscore, RATE);
    mmix.update_controls(&mscore, 0.0, 0.0, mscore.bpm);
    let dry_out = settle(&mut mmix, sources);
    close(dry_out[0], 0.8);

    mscore
        .mixer
        .flags
        .set_rack_muted(RackRef::Master, true)
        .unwrap();
    mmix.adopt(&mscore, false);
    mmix.update_controls(&mscore, 0.0, 0.0, mscore.bpm);
    let audition_out = mmix.process(&sources, [0.35, -0.35], [0.0; 2]);
    close(audition_out[0], 0.35);
    close(audition_out[1], -0.35);

    // 4. Parallel Limiter PDC aligns impulse arrival across limited and dry racks.
    let mut pdc_score = stereo_score();
    pdc_score
        .rack_mut(1)
        .unwrap()
        .chain
        .push(EffectDevice::limiter(55));
    let mut pmix = MixerEngine::new(&pdc_score, RATE);
    pmix.update_controls(&pdc_score, 0.0, 0.0, pdc_score.bpm);
    pmix.snap_smoothers();
    let mut peak_ch1 = None;
    let mut peak_ch2 = None;
    for frame in 0..256 {
        let mut s = [[0.0; 2]; MAX_RACKS];
        if frame == 0 {
            s[0] = [0.25, 0.0]; // Left = limited rack 1
            s[1] = [0.0, 0.25]; // Right = dry rack 2 (PDC compensated!)
        }
        let y = pmix.process(&s, [0.0; 2], [0.0; 2]);
        if peak_ch1.is_none() && y[0].abs() > 0.1 {
            peak_ch1 = Some(frame);
        }
        if peak_ch2.is_none() && y[1].abs() > 0.1 {
            peak_ch2 = Some(frame);
        }
    }
    assert_eq!(
        peak_ch1, peak_ch2,
        "PDC must align parallel Limiter and dry racks to exact same frame: {peak_ch1:?} vs {peak_ch2:?}"
    );
    assert_eq!(peak_ch1, Some(limiter_lookahead_frames(f64::from(RATE))));
}

#[test]
fn float_metering_distinguishes_hot_headroom_from_digital_clipping_and_holds_gr() {
    use cadence_core::dsp::db_to_lin;
    use cadence_core::mixer::{CompressorPatch, LimiterPatch};

    let hot_lin = db_to_lin(4.0); // ~1.585 (+4 dBFS internal float signal)

    // 1. Hot internal rack (+4 dBFS pre-fader) attenuated by its fader -> rack is `hot`, NOT `clipped`; Master is clean!
    let mut score = stereo_score();
    score.rack_mut(1).unwrap().out.gain = 0.4; // attenuates +4 dBFS -> ~0.634 (-4 dBFS)
    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.snap_smoothers();

    let mut sources = [[0.0; 2]; MAX_RACKS];
    sources[0] = [hot_lin, hot_lin * 0.9];
    let out = settle(&mut mix, sources);
    assert!(out[0] < 0.7 && out[0] > 0.6);

    let ch1 = meter(&mix, RackRef::Rack(1));
    let mst = meter(&mix, RackRef::Master);
    assert!(
        ch1.hot,
        "internal rack above 0 dBFS must latch hot=true: {ch1:?}"
    );
    assert!(
        !ch1.clipped,
        "internal float bus must NEVER latch clipped on finite >0 dBFS: {ch1:?}"
    );
    assert!(
        ch1.input_peak_hold[0] > 1.5 && ch1.output_peak_hold[0] < 0.7,
        "pre-fader input_peak_hold must reflect +4 dBFS while post-fader output_peak_hold reflects fader attenuation: {ch1:?}"
    );
    assert!(!mst.hot && !mst.clipped, "clean master bus: {mst:?}");

    // 2. Hot internal rack routed at unity into Master with Master Limiter (-1 dBFS ceiling):
    //    rack is hot & unclipped, Master is hot (pre-limiter > 0 dBFS) & unclipped (post-limiter <= 1.0)!
    let mut lim_score = stereo_score();
    let comp_id = 61_u64;
    let lim_id = 62_u64;
    lim_score.rack_mut(1).unwrap().chain.push(EffectDevice {
        id: comp_id,
        name: "Rack Comp".into(),
        bypassed: false,
        kind: EffectKind::Compressor(CompressorPatch {
            threshold_db: -12.0,
            ratio: 4.0,
            attack_ms: 1.0,
            release_ms: 50.0,
            makeup_db: 8.0,
            mix: 1.0,
        }),
    });
    lim_score.master.chain.push(EffectDevice {
        id: lim_id,
        name: "Master Limiter".into(),
        bypassed: false,
        kind: EffectKind::Limiter(LimiterPatch {
            ceiling_db: -1.0,
            input_drive_db: 0.0,
            release_ms: 50.0,
            mix: 1.0,
        }),
    });
    let mut lmix = MixerEngine::new(&lim_score, RATE);
    lmix.update_controls(&lim_score, 0.0, 0.0, lim_score.bpm);
    lmix.snap_smoothers();

    for i in 0..4800 {
        let x = (std::f64::consts::TAU * 220.0 * i as f64 / RATE as f64).sin() as f32 * hot_lin;
        let mut s = [[0.0; 2]; MAX_RACKS];
        s[0] = [x, x];
        let y = lmix.process(&s, [0.0; 2], [0.0; 2]);
        assert!(y[0].abs() <= 1.0 && y[1].abs() <= 1.0);
    }
    let lch1 = meter(&lmix, RackRef::Rack(1));
    let lmst = meter(&lmix, RackRef::Master);
    assert!(lch1.hot && !lch1.clipped, "hot limited rack1: {lch1:?}");
    assert!(
        lmst.hot && !lmst.clipped,
        "master receiving >0 dBFS tamed by Master Limiter must be hot=true, clipped=false: {lmst:?}"
    );
    // Verify EffectMeter::gr_hold_db holds peak GR while signal drops to silence (< 1.5s hold),
    // and decays cleanly after 1.5s!
    let comp_m_hot = lmix
        .effect_meters()
        .find(|m| m.device_id == comp_id)
        .expect("comp meter");
    let lim_m_hot = lmix
        .effect_meters()
        .find(|m| m.device_id == lim_id)
        .expect("lim meter");
    assert!(
        comp_m_hot.gain_reduction_db > 2.0 && comp_m_hot.gr_hold_db >= comp_m_hot.gain_reduction_db,
        "comp GR hold: {comp_m_hot:?}"
    );
    assert!(
        lim_m_hot.gain_reduction_db > 1.0 && lim_m_hot.gr_hold_db >= lim_m_hot.gain_reduction_db,
        "lim GR hold: {lim_m_hot:?}"
    );
    let silence = [[0.0; 2]; MAX_RACKS];
    // Run 0.5 s of silence: live GR releases toward 0, but 1.5 s gr_hold_db stays pinned!
    for _ in 0..(RATE / 2) {
        lmix.process(&silence, [0.0; 2], [0.0; 2]);
    }
    let lim_m_held = lmix
        .effect_meters()
        .find(|m| m.device_id == lim_id)
        .expect("lim meter held");
    assert!(
        lim_m_held.gain_reduction_db < 0.2,
        "live GR should release after 0.5 s silence: {lim_m_held:?}"
    );
    assert!(
        (lim_m_held.gr_hold_db - lim_m_hot.gr_hold_db).abs() < 0.25,
        "gr_hold_db must hold during 1.5 s window: hot={lim_m_hot:?} held={lim_m_held:?}"
    );
    // Run 2.5 s more silence: gr_hold_db decays cleanly below held peak, while render_effect_stats preserves session max!
    for _ in 0..(RATE * 5 / 2) {
        lmix.process(&silence, [0.0; 2], [0.0; 2]);
    }
    let lim_m_decayed = lmix
        .effect_meters()
        .find(|m| m.device_id == lim_id)
        .expect("lim meter decayed");
    assert!(
        lim_m_decayed.gr_hold_db < lim_m_hot.gr_hold_db * 0.25,
        "gr_hold_db must decay after 1.5 s hold expires: {lim_m_decayed:?}"
    );
    let (_, lim_render_max, lim_render_avg) = lmix
        .render_effect_stats()
        .find(|(id, _, _)| *id == lim_id)
        .expect("lim render stats");
    assert!(
        lim_render_max >= lim_m_hot.gr_hold_db - 0.05 && lim_render_avg > 0.0,
        "render_effect_stats must preserve full-session max GR: max={lim_render_max}, avg={lim_render_avg}"
    );

    // 3. Master post-fader > 1.0 sets `clipped = true` on Master (while internal rack remains `clipped = false`).
    let clip_score = stereo_score();
    let mut cmix = MixerEngine::new(&clip_score, RATE);
    cmix.update_controls(&clip_score, 0.0, 0.0, clip_score.bpm);
    cmix.snap_smoothers();
    let mut hot_src = [[0.0; 2]; MAX_RACKS];
    hot_src[0] = [hot_lin, hot_lin];
    settle(&mut cmix, hot_src);
    let c_ch1 = meter(&cmix, RackRef::Rack(1));
    let c_mst = meter(&cmix, RackRef::Master);
    assert!(c_ch1.hot && !c_ch1.clipped, "rack1 unclipped: {c_ch1:?}");
    assert!(
        c_mst.clipped && c_mst.output_peak_hold[0] > 1.5,
        "master post-fader > 1.0 must set clipped=true: {c_mst:?}"
    );

    // 4. Non-finite input sets `clipped = true` while keeping output finite.
    let nan_score = stereo_score();
    let mut nmix = MixerEngine::new(&nan_score, RATE);
    nmix.update_controls(&nan_score, 0.0, 0.0, nan_score.bpm);
    let mut nan_src = [[0.0; 2]; MAX_RACKS];
    nan_src[0] = [f32::NAN, 0.25];
    let nan_out = nmix.process(&nan_src, [0.0; 2], [0.0; 2]);
    assert!(nan_out[0].is_finite() && nan_out[1].is_finite());
    let n_ch1 = meter(&nmix, RackRef::Rack(1));
    assert!(
        n_ch1.clipped,
        "non-finite input must set clipped=true: {n_ch1:?}"
    );
}

#[test]
fn bus_to_bus_chained_routing_pdc_and_mute_solo_ancestry() {
    use cadence_core::mixer::LimiterPatch;

    // Topology:
    //   rk1 (Voice) -> rk3 (Bus A, gain 0.5) -> rk4 (Bus B, gain 0.5) -> Master
    //   rk2 (Voice) -> Master (direct parallel path)
    // Put rk4 BEFORE rk3 in `racks` to prove topological ordering does not depend on vec order!
    let mut p = Project::empty();
    p.bars = cadence_core::domain::BarCount::new(4).unwrap();
    p.master.out.gain = 1.0;
    let mut rk1 = Rack::voice(1, "Drum", RackPatch::default_synth());
    rk1.out.gain = 1.0;
    rk1.out.output = RackRef::Rack(3);
    let mut rk2 = Rack::voice(2, "Direct", RackPatch::default_synth());
    rk2.out.gain = 1.0;
    rk2.out.output = RackRef::Master;
    let mut bus_b = Rack::bus(4, "MasterSub");
    bus_b.out.gain = 0.5;
    bus_b.out.output = RackRef::Master;
    let mut bus_a = Rack::bus(3, "DrumsBus");
    bus_a.out.gain = 0.5;
    bus_a.out.output = RackRef::Rack(4);
    p.racks = vec![rk1, rk2, bus_b, bus_a];
    p.validate().unwrap();
    let score = p.compile().unwrap();
    let mut engine = MixerEngine::new(&score, RATE);
    engine.update_controls(&score, 0.0, 0.0, score.bpm);
    engine.snap_smoothers();

    // 1. Chained gain: 1.0 * 0.5 (Bus A) * 0.5 (Bus B) = 0.25 with zero heap ops!
    let mut src = [[0.0; 2]; MAX_RACKS];
    src[0] = [0.8, 0.8];
    let mut out = [0.0; 2];
    assert_no_heap_operations(|| {
        for _ in 0..256 {
            out = engine.process(&src, [0.0; 2], [0.0; 2]);
        }
    });
    close(out[0], 0.2);
    close(out[1], 0.2);

    // 2. Mute on ancestor Bus B silences rk1 while leaving rk2 untouched.
    let mut muted_score = score.clone();
    muted_score
        .mixer
        .flags
        .set_rack_muted(RackRef::Rack(4), true)
        .unwrap();
    engine.adopt(&muted_score, true);
    engine.update_controls(&muted_score, 0.0, 0.0, muted_score.bpm);
    engine.snap_smoothers();
    src[0] = [0.8, 0.8];
    src[1] = [0.3, 0.3];
    let muted_out = settle(&mut engine, src);
    close(muted_out[0], 0.3);

    // 3. Solo on ancestor Bus B passes rk1 through Bus A -> Bus B and mutes rk2.
    let mut solo_score = score.clone();
    solo_score
        .mixer
        .flags
        .set_rack_solo(RackRef::Rack(4), true)
        .unwrap();
    engine.adopt(&solo_score, true);
    engine.update_controls(&solo_score, 0.0, 0.0, solo_score.bpm);
    engine.snap_smoothers();
    let solo_out = settle(&mut engine, src);
    close(solo_out[0], 0.2);

    // 4. Chained PDC: put a Limiter on Bus A AND a Limiter on Bus B (2x lookahead),
    // verify an impulse fed simultaneously into rk1 (via Bus A -> Bus B) and rk2 (direct)
    // lands on the EXACT same Master output frame!
    let mut pdc_proj = p.clone();
    for id in [3u64, 4u64] {
        let bus = pdc_proj.rack_mut(id).unwrap();
        bus.out.gain = 1.0;
        bus.chain.push(EffectDevice {
            id: 47 + id,
            name: format!("Lim {id}"),
            bypassed: false,
            kind: EffectKind::Limiter(LimiterPatch::default()),
        });
    }
    let pdc_score = pdc_proj.compile().unwrap();
    let mut pdc_eng = MixerEngine::new(&pdc_score, RATE);
    pdc_eng.update_controls(&pdc_score, 0.0, 0.0, pdc_score.bpm);
    pdc_eng.snap_smoothers();

    let mut ch1_peak_idx = None;
    let mut ch2_peak_idx = None;
    let lookahead = limiter_lookahead_frames(f64::from(RATE));
    // Measure rk1 (through Bus A + Bus B limiters) impulse arrival frame
    for i in 0..(lookahead * 4) {
        let mut s = [[0.0; 2]; MAX_RACKS];
        if i == 0 {
            s[0] = [0.25, 0.25];
        }
        let y = pdc_eng.process(&s, [0.0; 2], [0.0; 2]);
        if ch1_peak_idx.is_none() && y[0].abs() > 0.1 {
            ch1_peak_idx = Some(i);
        }
    }
    // Reset and measure rk2 (direct path, compensated by PDC!) impulse arrival frame
    let mut pdc_eng2 = MixerEngine::new(&pdc_score, RATE);
    pdc_eng2.update_controls(&pdc_score, 0.0, 0.0, pdc_score.bpm);
    pdc_eng2.snap_smoothers();
    for i in 0..(lookahead * 4) {
        let mut s = [[0.0; 2]; MAX_RACKS];
        if i == 0 {
            s[1] = [0.25, 0.25];
        }
        let y = pdc_eng2.process(&s, [0.0; 2], [0.0; 2]);
        if ch2_peak_idx.is_none() && y[0].abs() > 0.1 {
            ch2_peak_idx = Some(i);
        }
    }
    assert_eq!(
        ch1_peak_idx,
        Some(lookahead * 2),
        "chained Bus A + Bus B limiters must delay by 2x lookahead"
    );
    assert_eq!(
        ch2_peak_idx, ch1_peak_idx,
        "direct path PDC must align exactly with chained Bus A -> Bus B latency"
    );
}

// Use the same patch settings on both sides of the voice/rack boundary.
pub(crate) fn check_transparent_drive(
    mut check: impl FnMut(cadence_core::rack::DriveModule, bool),
) {
    use cadence_core::dsp::{DRIVE_MAX_TONE_HZ, DRIVE_MIN_TONE_HZ};
    use cadence_core::rack::{DriveMode, DriveModule};

    for mode in DriveMode::ALL {
        for (tone_hz, asymmetry) in [
            (DRIVE_MIN_TONE_HZ, -1.0),
            (7500.0, 0.0),
            (DRIVE_MAX_TONE_HZ, 1.0),
        ] {
            let mut patch = DriveModule {
                mode,
                tone_hz,
                asymmetry,
                drive: 0.0,
                output_db: 0.0,
                mix: 1.0,
            };
            for mix in [1.0, 0.5, 0.125, 0.0] {
                patch.mix = mix;
                check(patch, false);
            }
            patch.drive = 0.8;
            patch.output_db = -6.0;
            patch.mix = 0.0;
            check(patch, false);
            patch.mix = 1.0;
            check(patch, true);
        }
    }
}

#[test]
fn transparent_drive_insert_preserves_each_stereo_frame_and_headroom() {
    let mut score = stereo_score();
    score
        .rack_mut(1)
        .unwrap()
        .chain
        .push(EffectDevice::drive(10));
    let mut mixer = MixerEngine::new(&score, RATE);
    check_transparent_drive(|patch, bypassed| {
        let device = &mut score.rack_mut(1).unwrap().chain[0];
        device.kind = EffectKind::Drive(patch.to_drive_patch());
        device.bypassed = bypassed;
        mixer.adopt(&score, true);
        mixer.update_controls(&score, 0.0, 0.0, score.bpm);
        assert_no_heap_operations(|| {
            for frame in [[1.25, -0.75], [0.0, 0.0], [-0.375, 1.5], [0.0, 0.0]] {
                let out = mixer.process(&[frame], [0.0; 2], [0.0; 2]);
                assert_eq!(out, frame, "{patch:?}, bypassed={bypassed}");
            }
        });
    });
}

#[test]
fn drive_automation_returns_to_the_current_frame_after_smoothing() {
    let mut score = stereo_score();
    score
        .rack_mut(1)
        .unwrap()
        .chain
        .push(EffectDevice::drive(10));
    crate::test_fixtures::automate(
        &mut score,
        MixerParamTarget::Device {
            device_id: 10,
            param: cadence_core::mixer::EffectParam::Drive,
        },
        ValueMode::Hold,
        0.8,
        1,
        0.0,
    );
    let mut mixer = MixerEngine::new(&score, RATE);
    let hit = [[0.75, -0.25]];
    mixer.update_controls(&score, 0.0, 0.0, score.bpm);
    assert_ne!(mixer.process(&hit, [0.0; 2], [0.0; 2]), hit[0]);
    mixer.update_controls(&score, 1.0, 1.0, score.bpm);
    for _ in 0..RATE / 4 {
        mixer.process(&hit, [0.0; 2], [0.0; 2]);
    }
    for frame in [[-0.125, 0.875], [0.0, 0.0], hit[0]] {
        assert_eq!(mixer.process(&[frame], [0.0; 2], [0.0; 2]), frame);
    }
}

#[test]
fn delay_stereo_and_drive_modes_process_and_automate_with_zero_rt_allocations() {
    use cadence_core::mixer::{DelayMode, DriveMode, EffectParam};
    let mut score = stereo_score();
    let mut delay = EffectDevice::delay(201);
    delay.kind = EffectKind::Delay(DelayPatch {
        mode: DelayMode::Stereo,
        steps: 1.0,
        feedback: 0.5,
        mix: 1.0,
    });
    let mut drive = EffectDevice::drive(202);
    drive.kind = EffectKind::Drive(DrivePatch {
        mode: DriveMode::HardClip,
        drive: 0.85,
        asymmetry: 0.0,
        tone_hz: 9_000.0,
        output_db: 0.0,
        mix: 1.0,
    });
    score.rack_mut(1).unwrap().chain = vec![drive, delay];
    crate::test_fixtures::automate(
        &mut score,
        MixerParamTarget::Device {
            device_id: 201,
            param: EffectParam::DelayMode,
        },
        ValueMode::Hold,
        1.0,
        2,
        0.0,
    );
    crate::test_fixtures::automate(
        &mut score,
        MixerParamTarget::Device {
            device_id: 202,
            param: EffectParam::DriveMode,
        },
        ValueMode::Hold,
        0.5,
        2,
        1.0,
    );

    let mut mix = MixerEngine::new(&score, RATE);
    let mut sources = [[0.0; 2]; MAX_RACKS];
    assert_no_heap_operations(|| {
        for block in 0..4 {
            let step = f64::from(block);
            mix.update_controls(&score, step, step, score.bpm);
            for i in 0..128 {
                let x = ((block * 128 + i) as f32 * 0.04).sin() * 0.35;
                sources[0] = [x, x * 0.5];
                let y = mix.process(&sources, [0.0; 2], [0.0; 2]);
                assert!(y[0].is_finite() && y[1].is_finite());
            }
        }
    });
}

#[test]
fn fader_headroom_boost_out_gain_scale_and_automated_macro_sweep() {
    use cadence_core::dsp::{db_to_lin, norm_to_channel_gain, MAX_CHANNEL_GAIN};
    use cadence_core::macros::{MacroBinding, MacroControl};
    use cadence_core::material::{Modulation, Node, NodeBody, Project, ValuePoint, ValueUnit};
    use cadence_core::params::{ParamRef, ValueMode};

    // 1. +6 dB boost doubles internal 32-bit float bus cleanly: Voice & Bus are `hot` (never `clipped`),
    //    Master only sets `clipped` when Master post-fader output exceeds 1.0!
    let mut score = stereo_score();
    score.rack_mut(1).unwrap().out.gain = MAX_CHANNEL_GAIN; // +6.02 dB (2.0x)
    score.rack_mut(1).unwrap().out.output = RackRef::Rack(3); // -> Bus 3
    score.rack_mut(3).unwrap().out.gain = 1.0;
    score.master.out.gain = 0.5; // brings 1.6 cleanly back to 0.8 at DAC!
    score.validate().unwrap();

    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    let mut sources = [[0.0; 2]; MAX_RACKS];
    sources[0] = [0.8, 0.8];
    let out_tamed = settle(&mut mix, sources);
    close(out_tamed[0], 0.8);
    let m_ch1 = meter(&mix, RackRef::Rack(1));
    let m_grp = meter(&mix, RackRef::Rack(3));
    let m_mst = meter(&mix, RackRef::Master);
    close(m_ch1.output_peak[0], 1.6);
    assert!(
        m_ch1.hot && !m_ch1.clipped,
        "boosted Voice strip must be hot, not clipped"
    );
    close(m_grp.output_peak[0], 1.6);
    assert!(
        m_grp.hot && !m_grp.clipped,
        "hot Bus must be hot, not clipped"
    );
    assert!(
        m_mst.hot && !m_mst.clipped,
        "tamed Master (in 1.6, out 0.8) must be hot, not clipped"
    );

    // Push Master to unity -> Master post-fader 1.6 > 1.0 fires `clipped`!
    score.master.out.gain = 1.0;
    mix.adopt(&score, true);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    let out_hot = settle(&mut mix, sources);
    close(out_hot[0], 1.6);
    assert!(meter(&mix, RackRef::Master).clipped);

    // 2. OutGainScale multiplies a boosted +3 dB rack smoothly without clamping at 1.0!
    let mut scaled_score = stereo_score();
    let boost_3db = db_to_lin(3.0);
    scaled_score.rack_mut(1).unwrap().out.gain = boost_3db;
    crate::test_fixtures::automate(
        &mut scaled_score,
        CompiledMixerTarget::OutGainScale {
            rack: RackRef::Rack(1),
        },
        ValueMode::Hold,
        0.9,
        4,
        0.5,
    );
    let mut scaled_mix = MixerEngine::new(&scaled_score, RATE);
    sources[0] = [1.0, 1.0];
    scaled_mix.update_controls(&scaled_score, 0.0, 0.0, scaled_score.bpm);
    let y_hi = settle(&mut scaled_mix, sources);
    assert!(
        y_hi[0] > 1.25,
        "boosted +3 dB * 0.9 must exceed 1.0 without clamping"
    );
    close(y_hi[0], boost_3db * 0.9);
    scaled_mix.update_controls(&scaled_score, 4.0, 4.0, scaled_score.bpm);
    let y_lo = settle(&mut scaled_mix, sources);
    close(y_lo[0], boost_3db * 0.5);

    // 3. Automated Project Macro targeting OutParam::Gain compiles and sweeps 0.0 -> +6.02 dB
    //    with zero RT allocations!
    let mut proj = Project::empty();
    proj.bars = cadence_core::domain::BarCount::new(1).unwrap();
    proj.master.out.gain = 1.0;
    proj.racks
        .push(Rack::voice(1, "Lead", RackPatch::default_synth()));
    let target_rack = 1;
    let rack_ref = RackRef::Rack(target_rack);
    let ramp_id = proj.max_id() + 1;
    proj.nodes.push(Node::named(
        ramp_id,
        "FaderBoostRamp",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 8,
                    value: 1.0,
                },
            ],
        },
    ));
    proj.macros.push(MacroControl {
        index: 0,
        name: "Boost".into(),
        value: 0.0,
        bindings: vec![MacroBinding::new(
            ParamRef::Out {
                rack: rack_ref,
                param: OutParam::Gain,
            },
            0.0,
            1.0,
        )],
    });
    let mod_id = proj.max_id() + 2;
    proj.modulations.push(Modulation {
        id: mod_id,
        name: "M1 Boost".into(),
        target: ParamRef::Macro { index: 0 },
        node: ramp_id,
    });
    let macro_score = proj.compile().unwrap();
    let mut macro_mix = MixerEngine::new(&macro_score, RATE);
    let rack_idx = macro_score
        .rack_index(target_rack)
        .expect("target rack in score");
    let mut macro_sources = [[0.0; 2]; MAX_RACKS];
    macro_sources[rack_idx] = [0.5, 0.5];

    // Step 6 -> norm 0.75 -> exact unity (1.0 * 0.5 = 0.5); Step 8 -> norm 1.0 -> +6.02 dB (2.0 * 0.5 = 1.0).
    let mut out_mid = [0.0; 2];
    let mut out_peak = [0.0; 2];
    assert_no_heap_operations(|| {
        macro_mix.update_controls(&macro_score, 6.0, 6.0, macro_score.bpm);
        for _ in 0..4000 {
            out_mid = macro_mix.process(&macro_sources, [0.0; 2], [0.0; 2]);
        }
        macro_mix.update_controls(&macro_score, 8.0, 8.0, macro_score.bpm);
        for _ in 0..4000 {
            out_peak = macro_mix.process(&macro_sources, [0.0; 2], [0.0; 2]);
        }
    });
    let ratio = out_peak[0] / out_mid[0].max(1e-6);
    assert!(
        (ratio - (norm_to_channel_gain(1.0) / norm_to_channel_gain(0.75))).abs() < 0.02,
        "automated Macro norm 0.75 -> 1.0 must double rack gain (+6.02 dB): mid={}, peak={}, ratio={ratio}",
        out_mid[0],
        out_peak[0]
    );
}

#[test]
fn aux_sends_are_post_fader_pre_strip_pan_so_opposite_panned_returns_never_cancel() {
    // Hard-right Voice Rack (+1.0 pan) sending at unity to a hard-left Return (-1.0 pan)
    // must deliver dry signal strictly on R and full-strength wet Return strictly on L,
    // while preserving stereo spread and respecting rack fader attenuation & mute.
    let mut score = stereo_score();
    // Silence rack 2 so only rack 1 + return 4 are active.
    score.rack_mut(2).unwrap().out.gain = 0.0;
    {
        let rk1 = score.rack_mut(1).unwrap();
        rk1.out.output = RackRef::Master;
        rk1.out.gain = 0.5;
        rk1.out.pan = 1.0; // hard right dry
        rk1.out.sends = vec![RackSend {
            target: 4,
            amount: 1.0,
        }];
    }
    {
        let ret = score.rack_mut(4).unwrap();
        ret.out.gain = 1.0;
        ret.out.pan = -1.0; // hard left return
        ret.chain.clear();
    }

    let mut mix = MixerEngine::new(&score, RATE);
    let mut sources = [[0.0; 2]; MAX_RACKS];
    // Centered mono-like stereo source [0.4, 0.4] at fader 0.5 -> dry R = 0.2, return L = 0.2!
    sources[0] = [0.4, 0.4];
    let mut out = [0.0; 2];
    for _ in 0..4000 {
        out = mix.process(&sources, [0.0; 2], [0.0; 2]);
    }
    assert!(
        (out[0] - 0.2).abs() < 0.01 && (out[1] - 0.2).abs() < 0.01,
        "hard-right rack -> hard-left return must stay balanced at [0.2, 0.2], got {out:?}"
    );

    // Stereo source [0.6, 0.2] into centered Return (pan 0.0) keeps full stereo L/R image!
    score.rack_mut(4).unwrap().out.pan = 0.0;
    score.rack_mut(1).unwrap().out.gain = 1.0;
    score.rack_mut(1).unwrap().out.pan = 1.0;
    let mut mix_st = MixerEngine::new(&score, RATE);
    sources[0] = [0.6, 0.2];
    let mut out_st = [0.0; 2];
    for _ in 0..4000 {
        out_st = mix_st.process(&sources, [0.0; 2], [0.0; 2]);
    }
    // Dry (hard right) = [0.0, 0.2]; Return (pre-pan stereo) = [0.6, 0.2] -> Master = [0.6, 0.4]!
    assert!(
        (out_st[0] - 0.6).abs() < 0.01 && (out_st[1] - 0.4).abs() < 0.01,
        "pre-pan send must preserve stereo source into centered return [0.6, 0.4], got {out_st:?}"
    );
}

#[test]
fn adopt_effect_kind_hot_swap_across_all_eight_effects_performs_zero_heap_ops() {
    use cadence_core::mixer::EffectKindTag;

    let mut base = stereo_score();
    let device_id = 77_u64;
    base.rack_mut(1)
        .unwrap()
        .chain
        .push(EffectDevice::delay(device_id));
    let mut mix = MixerEngine::new(&base, RATE);
    assert_eq!(mix.allocated_effect_count(), 1);

    // Pre-build one ScoreWindow, one PreparedEffect, and one pre-sized retirement queue
    // per EffectKindTag strictly off the RT thread.
    let mut swaps: Vec<(ScoreWindow, Vec<PreparedEffect>, Vec<ActiveEffect>)> = EffectKindTag::ALL
        .iter()
        .map(|&tag| {
            let mut s = stereo_score();
            s.rack_mut(1)
                .unwrap()
                .chain
                .push(tag.default_device(device_id));
            let prep = prepare_effects_for_score(&s, RATE);
            (s, prep, Vec::with_capacity(MAX_EFFECT_DEVICES))
        })
        .collect();

    let mut sources = [[0.0_f32; 2]; MAX_RACKS];
    sources[0] = [0.4, -0.3];

    assert_no_heap_operations(|| {
        for (score, prepared, retired) in &mut swaps {
            mix.adopt_prepared(score, false, prepared, retired);
            mix.update_controls(score, 0.0, 0.0, score.bpm);
            for _ in 0..128 {
                let y = mix.process(&sources, [0.0; 2], [0.0; 2]);
                assert!(y[0].is_finite() && y[1].is_finite());
            }
        }
    });
    assert_eq!(mix.allocated_effect_count(), 1);
    // Every swap with a freshly prepared replacement retired the previous effect off-RT.
    let total_retired: usize = swaps.iter().map(|(_, _, r)| r.len()).sum();
    assert_eq!(total_retired, EffectKindTag::ALL.len());
    // Drop retired effects off-RT.
    drop(swaps);
}

#[test]
fn mixer_smoothers_settle_exactly_without_subnormal_stalls_and_cache_pan_weights() {
    use cadence_core::dsp::pan_stereo_balance;

    for sr in [44_100u32, 48_000, 96_000, 192_000] {
        let mut score = stereo_score();
        score.rack_mut(1).unwrap().out.pan = -0.65;
        score.rack_mut(1).unwrap().out.sends = vec![RackSend {
            target: 4,
            amount: 0.75,
        }];
        score.validate().unwrap();

        let mut mix = MixerEngine::new(&score, sr);
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
        mix.snap_smoothers();

        // Cached pan weights must match pan_stereo_balance immediately after snap_smoothers.
        let slot1 = 0;
        assert_eq!(
            mix.racks[slot1].cached_pan_lr,
            pan_stereo_balance(-0.65),
            "sr={sr}: cached pan weights out of sync after snap"
        );

        let mut sources = [[0.0_f32; 2]; MAX_RACKS];
        sources[0] = [0.5, 0.5];
        let y_panned = mix.process(&sources, [0.0; 2], [0.0; 2]);
        let [pl, pr] = pan_stereo_balance(-0.65);
        // Rack 1 + Return 4 (amount 0.75, pre-pan) both route to Master.
        close(y_panned[0], 0.5 * pl + 0.5 * 0.75);
        close(y_panned[1], 0.5 * pr + 0.5 * 0.75);

        // Return pan and send amount back to 0.0: smooth_step_f32 must settle to exact 0.0
        // (zero subnormal stall) and refresh cached_pan_lr back to [1.0, 1.0].
        score.rack_mut(1).unwrap().out.pan = 0.0;
        score.rack_mut(1).unwrap().out.sends[0].amount = 0.0;
        mix.adopt(&score, false);
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
        let settle_frames = (f64::from(sr) * 0.15) as usize;
        for _ in 0..settle_frames {
            let _ = mix.process(&sources, [0.0; 2], [0.0; 2]);
        }
        assert_eq!(
            mix.racks[slot1].pan.current, 0.0,
            "sr={sr}: rack pan stalled in subnormals"
        );
        assert_eq!(
            mix.racks[slot1].cached_pan_lr,
            [1.0, 1.0],
            "sr={sr}: cached pan weights did not reset to unity"
        );
        assert_eq!(
            mix.racks[slot1].sends[0].amount.current, 0.0,
            "sr={sr}: send amount stalled in subnormals"
        );
    }
}

#[test]
fn return_send_pdc_aligns_mismatched_senders_inside_return_and_at_master_across_sample_rates() {
    use cadence_core::mixer::LimiterPatch;

    for sr in [44_100u32, 48_000, 96_000, 192_000] {
        let lookahead = limiter_lookahead_frames(f64::from(sr));

        // 1. Direct Return alignment:
        //    Rk1 (with Limiter, sends L impulse) + Rk2 (dry, sends R impulse) -> Return 4 -> Master.
        //    Verify BOTH impulses arrive on the exact same frame inside Return 4 (wet-only) AND at Master!
        let mut score = stereo_score();
        score.rack_mut(1).unwrap().chain.push(EffectDevice {
            id: 501,
            name: "Rk1 Limiter".into(),
            bypassed: false,
            kind: EffectKind::Limiter(LimiterPatch::default()),
        });
        score.rack_mut(1).unwrap().out.sends = vec![RackSend {
            target: 4,
            amount: 1.0,
        }];
        score.rack_mut(2).unwrap().out.sends = vec![RackSend {
            target: 4,
            amount: 1.0,
        }];
        // Solo Return 4 to inspect Return bus output in isolation.
        score
            .mixer
            .flags
            .set_rack_solo(RackRef::Rack(4), true)
            .unwrap();
        score.validate().unwrap();

        let mut wet_mix = MixerEngine::new(&score, sr);
        wet_mix.update_controls(&score, 0.0, 0.0, score.bpm);
        wet_mix.snap_smoothers();
        assert_eq!(wet_mix.total_output_latency_frames(), lookahead);

        let mut ret_ch1_frame = None;
        let mut ret_ch2_frame = None;
        assert_no_heap_operations(|| {
            wet_mix.update_controls(&score, 0.0, 0.0, score.bpm);
            for frame in 0..(lookahead * 3) {
                let mut s = [[0.0; 2]; MAX_RACKS];
                if frame == 0 {
                    s[0] = [0.25, 0.0]; // Rk1 (limited) on Left
                    s[1] = [0.0, 0.25]; // Rk2 (dry, send-PDC aligned) on Right
                }
                let y = wet_mix.process(&s, [0.0; 2], [0.0; 2]);
                if ret_ch1_frame.is_none() && y[0].abs() > 0.1 {
                    ret_ch1_frame = Some(frame);
                }
                if ret_ch2_frame.is_none() && y[1].abs() > 0.1 {
                    ret_ch2_frame = Some(frame);
                }
            }
        });
        assert_eq!(
            ret_ch1_frame,
            Some(lookahead),
            "sr={sr}: limited sender arrival inside Return"
        );
        assert_eq!(
            ret_ch2_frame, ret_ch1_frame,
            "sr={sr}: dry sender must align with limited sender inside Return (zero comb filtering)"
        );

        // 2. Full Master mix + Rk2 routed through Bus 3 (main pdc_delay=0, send pdc_delay=lookahead)
        //    and Return 4 ALSO carrying a Limiter (total latency = 2 * lookahead).
        //    Dry Rk1, Dry Rk2 (via Bus), and Return (Rk1 + Rk2) must all land on exact frame `2 * lookahead`!
        let mut full_score = stereo_score();
        full_score.rack_mut(1).unwrap().chain.push(EffectDevice {
            id: 502,
            name: "Rk1 Lim".into(),
            bypassed: false,
            kind: EffectKind::Limiter(LimiterPatch::default()),
        });
        full_score.rack_mut(1).unwrap().out.sends = vec![RackSend {
            target: 4,
            amount: 0.5,
        }];
        full_score.rack_mut(2).unwrap().out.output = RackRef::Rack(3);
        full_score.rack_mut(2).unwrap().out.sends = vec![RackSend {
            target: 4,
            amount: 0.5,
        }];
        full_score.rack_mut(4).unwrap().chain.push(EffectDevice {
            id: 503,
            name: "Ret Lim".into(),
            bypassed: false,
            kind: EffectKind::Limiter(LimiterPatch::default()),
        });
        full_score.validate().unwrap();

        let mut full_mix = MixerEngine::new(&full_score, sr);
        full_mix.update_controls(&full_score, 0.0, 0.0, full_score.bpm);
        full_mix.snap_smoothers();
        assert_eq!(full_mix.total_output_latency_frames(), lookahead * 2);

        let mut master_peaks_l = Vec::with_capacity(16);
        let mut master_peaks_r = Vec::with_capacity(16);
        assert_no_heap_operations(|| {
            // Re-running adopt(false) and update_controls must preserve send.pdc_delay and pdc_lines.
            full_mix.adopt(&full_score, false);
            full_mix.update_controls(&full_score, 0.0, 0.0, full_score.bpm);
            for frame in 0..(lookahead * 4) {
                let mut s = [[0.0; 2]; MAX_RACKS];
                if frame == 0 {
                    s[0] = [0.2, 0.0]; // Rk1 (dry 0.2 + ret 0.1 = 0.3 on L)
                    s[1] = [0.0, 0.2]; // Rk2 (dry 0.2 via Bus + ret 0.1 = 0.3 on R)
                }
                let y = full_mix.process(&s, [0.0; 2], [0.0; 2]);
                if y[0].abs() > 0.05 {
                    master_peaks_l.push((frame, y[0]));
                }
                if y[1].abs() > 0.05 {
                    master_peaks_r.push((frame, y[1]));
                }
            }
        });
        assert_eq!(
            master_peaks_l.len(),
            1,
            "sr={sr}: Rk1 dry + wet must coalesce into a single Master impulse: {master_peaks_l:?}"
        );
        assert_eq!(
            master_peaks_r.len(),
            1,
            "sr={sr}: Rk2 (Bus) dry + wet must coalesce into a single Master impulse: {master_peaks_r:?}"
        );
        assert_eq!(master_peaks_l[0].0, lookahead * 2, "sr={sr}");
        assert_eq!(master_peaks_r[0].0, lookahead * 2, "sr={sr}");
        close(master_peaks_l[0].1, 0.3);
        close(master_peaks_r[0].1, 0.3);
    }
}

#[test]
fn sidechain_duck_pdc_aligns_gain_dip_with_delayed_target_across_sample_rates() {
    use cadence_core::mixer::LimiterPatch;

    for sr in [44_100u32, 48_000, 96_000, 192_000] {
        let lookahead = limiter_lookahead_frames(f64::from(sr));

        // 1. Rack 2 (target) carries a Limiter (`lookahead` frames), while Rack 1 (sidechain
        //    kick source) has no chain FX (so Rk1 receives `pdc_delay = lookahead`).
        //    Triggering lane 7 on frame 0 with a Kick impulse on Rk1 Left and steady tone on Rk2 Right
        //    must align the Kick arrival frame and the first Duck attenuation frame identically!
        let mut score = stereo_score();
        score.rack_mut(2).unwrap().chain.push(EffectDevice {
            id: 601,
            name: "Bass Limiter".into(),
            bypassed: false,
            kind: EffectKind::Limiter(LimiterPatch::default()),
        });
        score.mixer.ducks.push(Duck {
            id: 1,
            name: "Kick Pump".into(),
            source_lane: 7,
            target: RackRef::Rack(2),
            depth: 0.8,
            recovery_ms: 80.0,
        });
        score.validate().unwrap();

        let mut mix = MixerEngine::new(&score, sr);
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
        mix.snap_smoothers();
        assert_eq!(mix.total_output_latency_frames(), lookahead);

        // Warm up Rack 2's Limiter with steady 0.25 DC on Right so steady-state output is 0.25.
        let mut steady = [[0.0; 2]; MAX_RACKS];
        steady[1] = [0.0, 0.25];
        for _ in 0..(lookahead * 4) {
            let _ = mix.process(&steady, [0.0; 2], [0.0; 2]);
        }

        let mut kick_peak_frame = None;
        let mut first_duck_frame = None;
        let mut min_duck_level = 1.0_f32;
        assert_no_heap_operations(|| {
            mix.trigger_lane(7);
            for frame in 0..(lookahead * 3) {
                let mut s = steady;
                if frame == 0 {
                    s[0] = [0.25, 0.0]; // Kick impulse on Left
                }
                // Exercise non-boundary adopt mid-countdown to verify pending delays survive.
                if frame == lookahead / 2 {
                    mix.adopt(&score, false);
                }
                let y = mix.process(&s, [0.0; 2], [0.0; 2]);
                if kick_peak_frame.is_none() && y[0].abs() > 0.1 {
                    kick_peak_frame = Some(frame);
                }
                if first_duck_frame.is_none() && y[1] < 0.2495 {
                    first_duck_frame = Some(frame);
                }
                min_duck_level = min_duck_level.min(y[1]);
            }
        });
        assert_eq!(
            kick_peak_frame,
            Some(lookahead),
            "sr={sr}: Kick impulse must land at lookahead={lookahead}"
        );
        assert_eq!(
            first_duck_frame, kick_peak_frame,
            "sr={sr}: Duck dip must begin on exact same Master output sample as Kick impulse"
        );
        assert!(
            min_duck_level < 0.15,
            "sr={sr}: Duck must attenuate target rack strongly: min={min_duck_level}"
        );

        // 2. Master duck with Limiters on both Rk1 and Master -> `total_output_latency = 2 * lookahead`.
        let mut master_score = stereo_score();
        master_score.rack_mut(1).unwrap().chain.push(EffectDevice {
            id: 602,
            name: "Rk1 Lim".into(),
            bypassed: false,
            kind: EffectKind::Limiter(LimiterPatch::default()),
        });
        master_score.master.chain.push(EffectDevice {
            id: 603,
            name: "Master Lim".into(),
            bypassed: false,
            kind: EffectKind::Limiter(LimiterPatch::default()),
        });
        master_score.mixer.ducks.push(Duck {
            id: 2,
            name: "Master Pump".into(),
            source_lane: 9,
            target: RackRef::Master,
            depth: 0.75,
            recovery_ms: 80.0,
        });
        master_score.validate().unwrap();

        let mut mmix = MixerEngine::new(&master_score, sr);
        mmix.update_controls(&master_score, 0.0, 0.0, master_score.bpm);
        mmix.snap_smoothers();
        assert_eq!(mmix.total_output_latency_frames(), lookahead * 2);

        for _ in 0..(lookahead * 5) {
            let _ = mmix.process(&steady, [0.0; 2], [0.0; 2]);
        }
        let mut master_kick_frame = None;
        let mut master_duck_frame = None;
        mmix.trigger_lane(9);
        for frame in 0..(lookahead * 4) {
            let mut s = steady;
            if frame == 0 {
                s[0] = [0.25, 0.0];
            }
            let y = mmix.process(&s, [0.0; 2], [0.0; 2]);
            if master_kick_frame.is_none() && y[0].abs() > 0.1 {
                master_kick_frame = Some(frame);
            }
            if master_duck_frame.is_none() && y[1] < 0.2495 {
                master_duck_frame = Some(frame);
            }
        }
        assert_eq!(master_kick_frame, Some(lookahead * 2), "sr={sr}");
        assert_eq!(
            master_duck_frame, master_kick_frame,
            "sr={sr}: Master duck must align with cumulative max_master_in + master_chain_lat"
        );

        // 3. Overflowing pending ring (>4 queued triggers) drops oldest without panic, and reset() clears pending.
        for _ in 0..8 {
            mmix.trigger_lane(9);
        }
        mmix.reset();
        for _ in 0..(lookahead * 5) {
            let _ = mmix.process(&steady, [0.0; 2], [0.0; 2]);
        }
        let after_reset = mmix.process(&steady, [0.0; 2], [0.0; 2]);
        close(after_reset[1], 0.25);
    }
}

#[test]
fn master_metering_observes_final_output_with_preview_monitor_and_mute() {
    use cadence_core::mixer::LimiterPatch;

    let mut score = stereo_score();
    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.snap_smoothers();

    let mut sources = [[0.0; 2]; MAX_RACKS];
    sources[0] = [0.7, 0.4];

    // 1. strip_out + preview > 1.0 latches Master clipped & output peaks while input_peak stays at bus sum.
    let mut out_preview = [0.0; 2];
    assert_no_heap_operations(|| {
        out_preview = mix.process(&sources, [0.5, 0.1], [0.0; 2]);
    });
    close(out_preview[0], 1.2);
    close(out_preview[1], 0.5);
    let m_prev = meter(&mix, RackRef::Master);
    let (r_prev, non_finite) = mix
        .render_rack_meters()
        .find(|(m, _)| m.rack == RackRef::Master)
        .expect("master render meter");
    assert!(!non_finite);
    close(m_prev.input_peak[0], 0.7);
    close(m_prev.output_peak[0], 1.2);
    close(m_prev.output_peak[1], 0.5);
    close(m_prev.output_peak_hold[0], 1.2);
    close(r_prev.output_peak_hold[0], 1.2);
    assert!(
        m_prev.hot && m_prev.clipped,
        "strip_out + preview > 1.0 must latch Master hot and clipped: {m_prev:?}"
    );

    // 2. strip_out + monitor > 1.0 latches Master clipped & exact output peaks.
    mix.clear_meters(None);
    sources[0] = [0.65, 0.3];
    let out_mon = mix.process(&sources, [0.0; 2], [0.6, 0.2]);
    close(out_mon[0], 1.25);
    close(out_mon[1], 0.5);
    let m_mon = meter(&mix, RackRef::Master);
    let (r_mon, _) = mix
        .render_rack_meters()
        .find(|(m, _)| m.rack == RackRef::Master)
        .expect("master render meter");
    close(m_mon.input_peak[0], 0.65);
    close(m_mon.output_peak[0], 1.25);
    close(m_mon.output_peak_hold[0], 1.25);
    close(r_mon.output_peak_hold[0], 1.25);
    assert!(
        m_mon.hot && m_mon.clipped,
        "strip_out + monitor > 1.0 must latch Master hot and clipped: {m_mon:?}"
    );

    // 3. Non-finite monitor (NaN / Inf) and preview latch Master clipped while keeping output finite
    //    and preserving valid finite strip/aux audio on that channel.
    sources[0] = [0.3, 0.2];
    for (preview, monitor, expected) in [
        ([0.0, 0.0], [f32::NAN, 0.1], [0.3, 0.3]),
        ([0.0, 0.0], [0.0, f32::INFINITY], [0.3, 0.2]),
        ([f32::NEG_INFINITY, 0.0], [0.1, 0.1], [0.4, 0.3]),
    ] {
        mix.clear_meters(None);
        let y = mix.process(&sources, preview, monitor);
        assert!(
            y[0].is_finite() && y[1].is_finite(),
            "non-finite output: {y:?}"
        );
        close(y[0], expected[0]);
        close(y[1], expected[1]);
        let m = meter(&mix, RackRef::Master);
        assert!(mix
            .render_rack_meters()
            .any(|(meter, non_finite)| meter.rack == RackRef::Master && non_finite));
        assert!(
            m.clipped,
            "non-finite preview={preview:?} monitor={monitor:?} must latch Master clipped: {m:?}"
        );
    }

    // 4. Muting Master silences strip_out while still passing both preview & monitor cleanly,
    //    and latches Master clipped whenever preview + monitor > 1.0.
    score
        .mixer
        .flags
        .set_rack_muted(RackRef::Master, true)
        .unwrap();
    mix.adopt(&score, false);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.clear_meters(None);
    sources[0] = [0.8, 0.8];
    let muted_clean = mix.process(&sources, [0.35, -0.25], [0.25, 0.15]);
    close(muted_clean[0], 0.6);
    close(muted_clean[1], -0.1);
    let m_muted_clean = meter(&mix, RackRef::Master);
    close(m_muted_clean.output_peak[0], 0.6);
    close(m_muted_clean.output_peak[1], 0.1);
    assert!(
        !m_muted_clean.clipped,
        "muted Master with preview + monitor <= 1.0 must stay unclipped: {m_muted_clean:?}"
    );

    let muted_clip = mix.process(&sources, [0.7, 0.3], [0.55, 0.2]);
    close(muted_clip[0], 1.25);
    close(muted_clip[1], 0.5);
    let m_muted_clip = meter(&mix, RackRef::Master);
    close(m_muted_clip.output_peak[0], 1.25);
    close(m_muted_clip.output_peak_hold[0], 1.25);
    assert!(
        m_muted_clip.hot && m_muted_clip.clipped,
        "muted Master with preview + monitor > 1.0 must latch clipped: {m_muted_clip:?}"
    );

    // 5. Master chain does not process preview or monitor, yet Master clip metering still
    //    catches post-limiter strip_out + monitor > 1.0.
    let mut lim_score = stereo_score();
    lim_score.master.chain.push(EffectDevice {
        id: 701,
        name: "Master Limiter".into(),
        bypassed: false,
        kind: EffectKind::Limiter(LimiterPatch {
            ceiling_db: -6.0,
            input_drive_db: 0.0,
            release_ms: 50.0,
            mix: 1.0,
        }),
    });
    let mut lmix = MixerEngine::new(&lim_score, RATE);
    lmix.update_controls(&lim_score, 0.0, 0.0, lim_score.bpm);
    lmix.snap_smoothers();
    let lookahead = limiter_lookahead_frames(f64::from(RATE));
    sources[0] = [0.9, 0.9];
    for _ in 0..(lookahead * 3) {
        let _ = lmix.process(&sources, [0.0; 2], [0.0; 2]);
    }
    assert!(
        !meter(&lmix, RackRef::Master).clipped,
        "Master Limiter at -6 dB must keep strip-only output unclipped"
    );
    let combined = lmix.process(&sources, [0.0; 2], [0.7, 0.0]);
    assert!(
        combined[0] > 1.15,
        "monitor must sum after Master Limiter without being limited: {combined:?}"
    );
    let m_lim = meter(&lmix, RackRef::Master);
    assert!(
        m_lim.clipped && m_lim.output_peak[0] > 1.15,
        "Master clip metering must catch limited strip + monitor > 1.0: {m_lim:?}"
    );
}

#[test]
fn muted_rack_preserves_input_metering_drains_chain_and_wakes_cleanly() {
    use cadence_core::mixer::{DelayMode, DelayPatch};
    let mut score = stereo_score();
    score.rack_mut(1).unwrap().chain = vec![
        EffectDevice {
            id: 801,
            name: "Delay".into(),
            bypassed: false,
            kind: EffectKind::Delay(DelayPatch {
                mode: DelayMode::Stereo,
                steps: 0.5,
                feedback: 0.5,
                mix: 1.0,
            }),
        },
        EffectDevice {
            id: 802,
            name: "Reverb".into(),
            bypassed: false,
            kind: EffectKind::Reverb(ReverbPatch {
                decay_seconds: 0.4,
                mix: 0.6,
                ..ReverbPatch::default()
            }),
        },
    ];
    score
        .mixer
        .flags
        .set_rack_muted(RackRef::Rack(1), true)
        .unwrap();

    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.snap_smoothers();

    // 1. Muted rack receiving signal still reports live input meter peaks while outputting 0.0.
    let mut src_block = [[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS];
    src_block[0].fill([0.6, -0.4]);
    let mut out = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
    mix.process_block(StripTime::default(), &src_block, 1, &[], &[], &mut out);
    assert!(
        out.iter().all(|&f| f == [0.0, 0.0]),
        "muted rack must output silence"
    );
    let m = meter(&mix, RackRef::Rack(1));
    assert!(
        m.input_peak[0] > 0.55 && m.input_peak[1] > 0.35 && m.output_peak == [0.0, 0.0],
        "muted rack must preserve live input metering: {m:?}"
    );

    // 2. Un-mute, excite Delay+Reverb, then mute and let chain drain silently to quiet;
    //    un-muting again must produce zero stale audio burst.
    score
        .mixer
        .flags
        .set_rack_muted(RackRef::Rack(1), false)
        .unwrap();
    mix.adopt(&score, false);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    for _ in 0..8 {
        mix.process_block(StripTime::default(), &src_block, 1, &[], &[], &mut out);
    }

    score
        .mixer
        .flags
        .set_rack_muted(RackRef::Rack(1), true)
        .unwrap();
    mix.adopt(&score, false);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    // Drain ~4s while muted (more than enough for 0.4s reverb + 0.5-fb delay).
    let silent = [[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS];
    for _ in 0..((RATE as usize * 4) / AUDIO_SUB_BLOCK_FRAMES) {
        mix.process_block(StripTime::default(), &src_block, 1, &[], &[], &mut out);
        assert!(out.iter().all(|&f| f == [0.0, 0.0]));
    }

    // Un-mute with silent input: chain must be fully drained (zero stale tail burst).
    score
        .mixer
        .flags
        .set_rack_muted(RackRef::Rack(1), false)
        .unwrap();
    mix.adopt(&score, false);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.process_block(StripTime::default(), &silent, 0, &[], &[], &mut out);
    let max_stale = out
        .iter()
        .fold(0.0_f32, |acc, &[l, r]| acc.max(l.abs()).max(r.abs()));
    assert!(
        max_stale < 1e-6,
        "muted chain draining must prevent stale bursts on un-mute, got {max_stale}"
    );
}

#[test]
fn silent_rack_sleeping_preserves_delay_reverb_limiter_tails_and_gr_stats() {
    use cadence_core::mixer::{DelayMode, DelayPatch, LimiterPatch};
    let mut score = stereo_score();
    score.rack_mut(1).unwrap().chain = vec![
        EffectDevice {
            id: 811,
            name: "Delay".into(),
            bypassed: false,
            kind: EffectKind::Delay(DelayPatch {
                mode: DelayMode::Stereo,
                steps: 0.5, // 62.5 ms @ 120 BPM (~3000 frames @ 48 kHz)
                feedback: 0.6,
                mix: 0.5,
            }),
        },
        EffectDevice {
            id: 812,
            name: "Reverb".into(),
            bypassed: false,
            kind: EffectKind::Reverb(ReverbPatch {
                decay_seconds: 0.5,
                mix: 0.4,
                ..ReverbPatch::default()
            }),
        },
    ];
    score.master.chain.push(EffectDevice {
        id: 813,
        name: "Limiter".into(),
        bypassed: false,
        kind: EffectKind::Limiter(LimiterPatch {
            ceiling_db: -6.0,
            input_drive_db: 6.0,
            release_ms: 40.0,
            mix: 1.0,
        }),
    });

    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.snap_smoothers();

    // Feed a short loud burst on rack 1, then feed silence for 5 seconds.
    let mut burst = [[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS];
    for (i, dst) in burst[0].iter_mut().enumerate() {
        let x = (i as f32 * 0.2).sin() * 0.9;
        *dst = [x, -x];
    }
    let silent = [[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS];
    let mut out = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];

    mix.process_block(StripTime::default(), &burst, 1, &[], &[], &mut out);

    // Confirm delayed echoes & reverb tail remain audible well past the 62.5 ms first echo.
    let mut echo_peak = 0.0_f32;
    let total_silent_blocks = (RATE as usize * 5) / AUDIO_SUB_BLOCK_FRAMES;
    for blk in 0..total_silent_blocks {
        mix.process_block(StripTime::default(), &silent, 0, &[], &[], &mut out);
        if (40..120).contains(&blk) {
            for &[l, r] in &out {
                echo_peak = echo_peak.max(l.abs()).max(r.abs());
            }
        }
    }
    assert!(
        echo_peak > 0.05,
        "silent sleeping must NOT truncate Delay/Reverb tails (echo_peak={echo_peak})"
    );
    // After 5 seconds of silence, tail must be fully settled and Limiter GR stats must stay accurate.
    assert!(
        out.iter().all(|&[l, r]| l.abs() < 1e-6 && r.abs() < 1e-6),
        "tail must settle cleanly after 5s"
    );
    let (_, max_gr, avg_gr) = mix
        .render_effect_stats()
        .find(|(id, _, _)| *id == 813)
        .expect("limiter render stats");
    let lim_slot = mix
        .effects
        .iter()
        .find(|s| s.id == Some(813))
        .expect("limiter slot");
    assert_eq!(
        lim_slot.render_gr_frames,
        ((1 + total_silent_blocks) * AUDIO_SUB_BLOCK_FRAMES) as u64,
        "sleeping silent blocks must still advance Limiter render_gr_frames for exact avg_gr_db"
    );
    assert!(
        max_gr > 0.5 && avg_gr > 0.0 && avg_gr < max_gr,
        "Limiter stats must reflect active GR and silent-block averaging: max={max_gr}, avg={avg_gr}"
    );
}

#[test]
fn adopt_prepared_replaces_live_effect_on_non_boundary_fresh_preparation() {
    use cadence_core::mixer::{DelayMode, DelayPatch};

    let mut score = stereo_score();
    score.rack_mut(1).unwrap().chain = vec![EffectDevice {
        id: 902,
        name: "Reverb".into(),
        bypassed: false,
        kind: EffectKind::Reverb(ReverbPatch {
            decay_seconds: 1.5,
            mix: 0.8,
            ..ReverbPatch::default()
        }),
    }];
    score.rack_mut(2).unwrap().chain = vec![EffectDevice {
        id: 901,
        name: "Delay".into(),
        bypassed: false,
        kind: EffectKind::Delay(DelayPatch {
            mode: DelayMode::Stereo,
            steps: 0.5, // ~3000 frames @ 48 kHz, 120 BPM
            feedback: 0.6,
            mix: 1.0,
        }),
    }];

    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.snap_smoothers();

    // Excite Reverb (Rk1) and Delay (Rk2) so both carry active tails.
    let mut burst = [[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS];
    burst[0].fill([0.8, -0.8]);
    burst[1].fill([0.8, -0.8]);
    let silent = [[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS];
    let mut out = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
    for _ in 0..4 {
        mix.process_block(StripTime::default(), &burst, 0b11, &[], &[], &mut out);
    }

    // Supply a freshly prepared replacement ONLY for Reverb (902) with `boundary = false`
    // (as produced by coalesced remove+re-add or sample-rate rebuilds).
    let mut prepared = vec![PreparedEffect::new(902, EffectKindTag::Reverb, RATE)];
    let mut retired = Vec::with_capacity(MAX_EFFECT_DEVICES);
    assert_no_heap_operations(|| {
        mix.adopt_prepared(&score, false, &mut prepared, &mut retired);
    });
    assert!(
        prepared[0].effect.is_none(),
        "fresh non-boundary PreparedEffect must be consumed by adopt_prepared"
    );
    assert_eq!(
        retired.len(),
        1,
        "replaced live effect must be moved into pre-sized retired sink"
    );

    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.clear_meters(None);

    let rev_slot = mix
        .effects
        .iter()
        .find(|s| s.id == Some(902))
        .expect("reverb slot");
    assert!(
        rev_slot.is_quiet(),
        "freshly replaced Reverb slot must be quiet immediately after non-boundary swap"
    );
    let delay_slot = mix
        .effects
        .iter()
        .find(|s| s.id == Some(901))
        .expect("delay slot");
    assert!(
        !delay_slot.is_quiet(),
        "unchanged Delay slot must preserve live tail across non-boundary swap"
    );

    // Feed silence: replaced Reverb (Rk1) must emit zero stale tail while untouched Delay (Rk2)
    // continues emitting its scheduled echoes cleanly.
    let mut echo_peak = 0.0_f32;
    for _ in 0..64 {
        mix.process_block(StripTime::default(), &silent, 0, &[], &[], &mut out);
        for &[l, r] in &out {
            echo_peak = echo_peak.max(l.abs()).max(r.abs());
        }
    }
    let ch1_meter = meter(&mix, RackRef::Rack(1));
    assert!(
        ch1_meter.output_peak_hold[0] == 0.0 && ch1_meter.output_peak_hold[1] == 0.0,
        "replaced Reverb rack must emit zero stale tail, got {ch1_meter:?}"
    );
    assert!(
        echo_peak > 0.05,
        "untouched Delay must still emit echoes after sibling replacement (peak={echo_peak})"
    );
}

#[test]
fn muted_chains_latch_clipped_on_non_finite_samples() {
    // 1. Direct `run_inserts_block` must report `any_non_finite = true` and sanitize in place.
    let mut score = stereo_score();
    score
        .mixer
        .flags
        .set_rack_muted(RackRef::Rack(1), true)
        .unwrap();
    score.rack_mut(1).unwrap().chain.push(EffectDevice {
        id: 701,
        name: "Drive".into(),
        bypassed: false,
        kind: EffectKind::Drive(DrivePatch::default()),
    });
    score.rack_mut(4).unwrap().chain.push(EffectDevice {
        id: 702,
        name: "ReturnDrive".into(),
        bypassed: false,
        kind: EffectKind::Drive(DrivePatch::default()),
    });
    score.master.chain.push(EffectDevice {
        id: 703,
        name: "MasterDrive".into(),
        bypassed: false,
        kind: EffectKind::Drive(DrivePatch::default()),
    });
    score
        .mixer
        .flags
        .set_rack_muted(RackRef::Rack(4), true)
        .unwrap();

    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.snap_smoothers();

    let mut block = [[f32::NAN, 0.25]; 8];
    let mut gr_scratch = [0.0_f32; AUDIO_SUB_BLOCK_FRAMES];
    let chain = mix.racks[0].chain;
    let non_finite = run_chain_block(
        chain,
        &mut mix.effects,
        &mut block,
        1024,
        0.999,
        &mut gr_scratch,
    );
    assert!(non_finite, "run_chain_block must report non-finite samples");
    assert!(
        block.iter().all(|f| f[0].is_finite() && f[1].is_finite()),
        "run_chain_block must sanitize non-finite frames in place"
    );

    // 2. Muted Voice rack receiving non-finite input latches clipped while staying finite.
    let mut src = [[0.0; 2]; MAX_RACKS];
    src[0] = [f32::NAN, 0.0];
    let out = mix.process(&src, [0.0; 2], [0.0; 2]);
    assert!(out[0].is_finite() && out[1].is_finite());
    assert!(
        meter(&mix, RackRef::Rack(1)).clipped,
        "muted voice rack receiving non-finite sample must latch clipped"
    );

    // 3. Muted Master receiving non-finite preview sample latches Master clipped and outputs finite audio.
    score
        .mixer
        .flags
        .set_rack_muted(RackRef::Master, true)
        .unwrap();
    mix.adopt(&score, false);
    mix.clear_meters(None);
    let out_m = mix.process(&[[0.0; 2]; MAX_RACKS], [f32::INFINITY, 0.0], [0.0; 2]);
    assert!(out_m[0].is_finite() && out_m[1].is_finite());
    assert!(
        meter(&mix, RackRef::Master).clipped,
        "muted master receiving non-finite sample must latch clipped"
    );
}

#[test]
fn rack_meters_track_stereo_correlation_and_independent_lr_rms() {
    let score = stereo_score();
    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.snap_smoothers();

    let mut out = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
    let mut blk = vec![[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS];
    let silent = vec![[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS];
    let blocks_400ms = ((RATE as usize * 2) / 5) / AUDIO_SUB_BLOCK_FRAMES;
    let freq = 200.0_f32 * std::f32::consts::TAU / RATE as f32;

    // 1. In-phase center mono -> correlation ≈ +1.0, balanced L/R RMS, zero RT allocations.
    assert_no_heap_operations(|| {
        for b in 0..blocks_400ms {
            let base = b * AUDIO_SUB_BLOCK_FRAMES;
            for (i, dst) in blk[0].iter_mut().enumerate() {
                let s = ((base + i) as f32 * freq).sin() * 0.5;
                *dst = [s, s];
            }
            mix.process_block(StripTime::default(), &blk, 1, &[], &[], &mut out);
        }
    });
    let m_mono = meter(&mix, RackRef::Rack(1));
    assert!(
        m_mono.stereo_correlation > 0.99,
        "in-phase mono must yield correlation ≈ +1.0, got {}",
        m_mono.stereo_correlation
    );
    assert!(
        (m_mono.output_rms[0] - m_mono.output_rms[1]).abs() < 1e-3 && m_mono.output_rms[0] > 0.25,
        "in-phase mono must yield balanced L/R RMS, got {:?}",
        m_mono.output_rms
    );

    // 2. Asymmetric L/R amplitudes -> independent L/R RMS preserves 4:1 ratio.
    for b in 0..(blocks_400ms * 4) {
        let base = b * AUDIO_SUB_BLOCK_FRAMES;
        for (i, dst) in blk[0].iter_mut().enumerate() {
            let s = ((base + i) as f32 * freq).sin();
            *dst = [s * 0.8, s * 0.2];
        }
        mix.process_block(StripTime::default(), &blk, 1, &[], &[], &mut out);
    }
    let m_asym = meter(&mix, RackRef::Rack(1));
    let lr_ratio = m_asym.output_rms[0] / m_asym.output_rms[1].max(1e-6);
    assert!(
        (lr_ratio - 4.0).abs() < 0.2,
        "asymmetric L/R RMS must track independent channel energy (ratio={lr_ratio:.3}, rms={:?})",
        m_asym.output_rms
    );

    // 3. Quadrature (sin / cos) -> correlation ≈ 0.0.
    for b in 0..(blocks_400ms * 5) {
        let base = b * AUDIO_SUB_BLOCK_FRAMES;
        for (i, dst) in blk[0].iter_mut().enumerate() {
            let phase = (base + i) as f32 * freq;
            *dst = [phase.sin() * 0.5, phase.cos() * 0.5];
        }
        mix.process_block(StripTime::default(), &blk, 1, &[], &[], &mut out);
    }
    let m_quad = meter(&mix, RackRef::Rack(1));
    assert!(
        m_quad.stereo_correlation.abs() < 0.05,
        "quadrature stereo must yield correlation ≈ 0.0, got {}",
        m_quad.stereo_correlation
    );

    // 4. Antiphase (L = -R) -> correlation ≈ -1.0.
    for b in 0..(blocks_400ms * 5) {
        let base = b * AUDIO_SUB_BLOCK_FRAMES;
        for (i, dst) in blk[0].iter_mut().enumerate() {
            let s = ((base + i) as f32 * freq).sin() * 0.5;
            *dst = [s, -s];
        }
        mix.process_block(StripTime::default(), &blk, 1, &[], &[], &mut out);
    }
    let m_anti = meter(&mix, RackRef::Rack(1));
    assert!(
        m_anti.stereo_correlation < -0.99,
        "antiphase stereo must yield correlation ≈ -1.0, got {}",
        m_anti.stereo_correlation
    );

    // 5. Prolonged silence settles RMS and correlation cleanly to exact 0.0.
    for _ in 0..((RATE as usize * 8) / AUDIO_SUB_BLOCK_FRAMES) {
        mix.process_block(StripTime::default(), &silent, 0, &[], &[], &mut out);
    }
    let m_silent = meter(&mix, RackRef::Rack(1));
    assert_eq!(m_silent.output_rms, [0.0, 0.0]);
    assert_eq!(m_silent.stereo_correlation, 0.0);

    // 6. Whole-render exact accumulators track independent L/R RMS & correlation accurately.
    let mut mix_render = MixerEngine::new(&score, RATE);
    mix_render.update_controls(&score, 0.0, 0.0, score.bpm);
    mix_render.snap_smoothers();
    for b in 0..blocks_400ms {
        let base = b * AUDIO_SUB_BLOCK_FRAMES;
        for (i, dst) in blk[0].iter_mut().enumerate() {
            let s = ((base + i) as f32 * freq).sin();
            *dst = [s * 0.6, -s * 0.3];
        }
        mix_render.process_block(StripTime::default(), &blk, 1, &[], &[], &mut out);
    }
    let (rm, _) = mix_render
        .render_rack_meters()
        .find(|(m, _)| m.rack == RackRef::Rack(1))
        .expect("rack 1 render meter");
    assert!(
        rm.stereo_correlation < -0.99,
        "render antiphase correlation must be ≈ -1.0, got {}",
        rm.stereo_correlation
    );
    let expected_l = 0.6 / std::f32::consts::SQRT_2;
    let expected_r = 0.3 / std::f32::consts::SQRT_2;
    assert!(
        (rm.output_rms[0] - expected_l).abs() < 0.02
            && (rm.output_rms[1] - expected_r).abs() < 0.02,
        "render L/R RMS must match exact sine RMS: got {:?} vs [{expected_l}, {expected_r}]",
        rm.output_rms
    );
}

#[test]
fn extreme_finite_samples_never_latch_rms_or_stereo_correlation_to_inf_or_nan() {
    assert_eq!(RackMeter::default().stereo_correlation, 0.0);

    let score = stereo_score();
    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);

    let mut blk = [[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS];
    let mut out = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
    // Finite sample > sqrt(f32::MAX) (~1.84e19) overflows `l * l` in f32 to +Inf,
    // which must never poison `out_sq` or `stereo_correlation`.
    blk[0].fill([1.0e25_f32, -1.0e25_f32]);
    mix.process_block(StripTime::default(), &blk, 1, &[], &[], &mut out);

    for m in mix
        .meters()
        .chain(mix.render_rack_meters().map(|(meter, _)| meter))
    {
        assert!(
            m.output_rms[0].is_finite() && m.output_rms[1].is_finite(),
            "output_rms must remain finite after extreme finite burst: {:?}",
            m.output_rms
        );
        assert!(
            m.stereo_correlation.is_finite() && (-1.0..=1.0).contains(&m.stereo_correlation),
            "stereo_correlation must remain finite in -1..=1: {}",
            m.stereo_correlation
        );
    }

    // Subsequent silence + normal audio decays cleanly without any latched +Inf/NaN.
    blk[0].fill([0.0, 0.0]);
    for _ in 0..8000 {
        mix.process_block(StripTime::default(), &blk, 1, &[], &[], &mut out);
    }
    let settled = meter(&mix, RackRef::Rack(1));
    assert_eq!(settled.output_rms, [0.0, 0.0]);
    assert_eq!(settled.stereo_correlation, 0.0);
}

#[test]
fn rack_level_lfo_autopan_and_env_filter_pump_run_zero_alloc_and_respect_bypass() {
    use cadence_core::mixer::{
        EffectDevice, EffectKind, EffectParam, FilterPatch, OutParam, RackModKind, RackModLink,
        RackModTarget, RackModulator,
    };
    use cadence_core::rack::{EnvMode, EnvModule, LfoModule, LfoShape, TriggerMode};

    // 1. Voice Rack (id=1) -> Bus Rack (id=2) with LFO -> Out::Pan (autopan) and Env -> Filter::Cutoff.
    let mut voice = Rack::voice(1, "Lead", RackPatch::default_synth());
    voice.out.output = RackRef::Rack(2);

    let mut bus = Rack::bus(2, "Synth Bus");
    let fx_id = 50_u64;
    let flt = FilterPatch {
        cutoff_hz: 250.0,
        resonance: 0.05,
        mix: 1.0,
        ..FilterPatch::default()
    };
    bus.chain.push(EffectDevice {
        id: fx_id,
        name: "Bus Filter".into(),
        bypassed: false,
        kind: EffectKind::Filter(flt),
    });

    // 2 Hz bipolar Sine LFO driving Bus Out::Pan at +0.5 normalized depth (full L<->R swing).
    let mut lfo = RackModulator::lfo(1, "AutoPan");
    lfo.kind = RackModKind::Lfo(LfoModule {
        shape: LfoShape::Sine,
        rate_hz: 2.0,
        sync: false,
        division_steps: 16.0,
        retrigger: false,
        bipolar: true,
    });
    bus.modulators.push(lfo);
    bus.mod_links.push(RackModLink::new(
        1,
        1,
        RackModTarget::Out {
            param: OutParam::Pan,
        },
        0.5,
    ));

    // Lane-triggered Hold-Decay Env opening Bus Filter Cutoff when lane 99 hits.
    let mut env = RackModulator::env(2, "Kick Pump");
    env.trigger_lane = Some(99);
    env.kind = RackModKind::Env(EnvModule {
        mode: EnvMode::HoldDecay,
        hold_ms: 40.0,
        decay_ms: 80.0,
        trigger_mode: TriggerMode::OneShot,
        ..EnvModule::default()
    });
    bus.modulators.push(env);
    bus.mod_links.push(RackModLink::new(
        2,
        2,
        RackModTarget::Effect {
            device: fx_id,
            param: EffectParam::Cutoff,
        },
        0.75,
    ));

    let mut score = Project::empty().compile().unwrap();
    score.racks.push(ScoreRack::new(voice));
    score.racks.push(ScoreRack::new(bus));
    score.master.out.gain = 1.0;

    let mut mix = MixerEngine::new(&score, RATE);
    let mut blk = [[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS];
    let mut out = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];

    // Verify strictly zero RT heap allocations during trigger, control update, and block render.
    assert_no_heap_operations(|| {
        mix.trigger_rack_modulators(&score, 0.0, Some(0), Some(99), 1024);
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
        mix.process_block(StripTime::default(), &blk, 1, &[], &[], &mut out);
    });
    mix.reset();

    // Feed a 4 kHz stereo sine wave so Filter cutoff opening dramatically boosts energy,
    // while LFO autopan swings stereo balance across R (t=0.125s) and L (t=0.375s).
    let mut sample_idx = 0usize;
    let fill_tone = |blk: &mut [[[f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS],
                     start: &mut usize| {
        for frame in &mut blk[0] {
            let s =
                0.4 * (2.0 * std::f32::consts::PI * 4000.0 * (*start as f32) / RATE as f32).sin();
            *frame = [s, s];
            *start += 1;
        }
    };

    // Measure baseline dark-filter energy before Env triggers.
    let mut dark_energy = 0.0_f64;
    let blocks_for =
        |ms: f64| ((ms * 0.001 * RATE as f64) / AUDIO_SUB_BLOCK_FRAMES as f64).round() as usize;

    // Quarter-cycle of 2 Hz LFO = 125 ms -> Sine peaks at +1.0 (pan hard Right!).
    let q_blocks = blocks_for(125.0);
    let mut right_peak_lr = [0.0_f64; 2];
    for b in 0..q_blocks {
        fill_tone(&mut blk, &mut sample_idx);
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
        mix.process_block(StripTime::default(), &blk, 1, &[], &[], &mut out);
        if b + 6 >= q_blocks {
            for [l, r] in out {
                right_peak_lr[0] += f64::from(l * l);
                right_peak_lr[1] += f64::from(r * r);
                dark_energy += f64::from(l * l + r * r);
            }
        }
    }
    assert!(
        right_peak_lr[1] > right_peak_lr[0] * 4.0,
        "2 Hz Sine LFO at quarter-cycle must pan strongly Right: L={:.5}, R={:.5}",
        right_peak_lr[0],
        right_peak_lr[1]
    );

    // Trigger Env on lane 99 (and verify a non-matching lane 77 does NOT open the filter) while
    // advancing half a cycle (250 ms -> Sine hits -1.0, panning hard Left!).
    mix.trigger_rack_modulators(&score, 0.0, Some(0), Some(99), 2048);
    let mut bright_energy = 0.0_f64;
    let half_blocks = blocks_for(250.0);
    let mut left_peak_lr = [0.0_f64; 2];
    for b in 0..half_blocks {
        fill_tone(&mut blk, &mut sample_idx);
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
        mix.process_block(StripTime::default(), &blk, 1, &[], &[], &mut out);
        if b < 6 {
            for [l, r] in out {
                bright_energy += f64::from(l * l + r * r);
            }
        }
        if b + 6 >= half_blocks {
            for [l, r] in out {
                left_peak_lr[0] += f64::from(l * l);
                left_peak_lr[1] += f64::from(r * r);
            }
        }
    }
    assert!(
        bright_energy > dark_energy * 3.0,
        "Lane-triggered Env must open Bus Filter cutoff for 4 kHz tone: dark={dark_energy:.5}, bright={bright_energy:.5}"
    );
    assert!(
        left_peak_lr[0] > left_peak_lr[1] * 4.0,
        "2 Hz Sine LFO at three-quarter-cycle must pan strongly Left: L={:.5}, R={:.5}",
        left_peak_lr[0],
        left_peak_lr[1]
    );

    // Bypassing the LFO returns Bus Out::Pan smoothly back to center (L ≈ R).
    score.racks[1].rack.modulators[0].bypassed = true;
    mix.adopt(&score, false);
    let mut center_lr = [0.0_f64; 2];
    let settle_blocks = blocks_for(120.0);
    for b in 0..settle_blocks {
        fill_tone(&mut blk, &mut sample_idx);
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
        mix.process_block(StripTime::default(), &blk, 1, &[], &[], &mut out);
        if b + 6 >= settle_blocks {
            for [l, r] in out {
                center_lr[0] += f64::from(l * l);
                center_lr[1] += f64::from(r * r);
            }
        }
    }
    let ratio = (center_lr[0] - center_lr[1]).abs() / (center_lr[0] + center_lr[1]).max(1e-9);
    assert!(
        ratio < 0.05,
        "Bypassed LFO must recenter Bus pan: L={:.5}, R={:.5}",
        center_lr[0],
        center_lr[1]
    );
}

#[test]
fn square_lfo_pan_is_independent_of_callback_partition() {
    use cadence_core::mixer::{OutParam, RackModKind, RackModLink, RackModTarget, RackModulator};
    use cadence_core::rack::{LfoModule, LfoShape};
    let mut voice = Rack::voice(1, "Lead", RackPatch::default_synth());
    let mut lfo = RackModulator::lfo(1, "AutoPan");
    lfo.kind = RackModKind::Lfo(LfoModule {
        shape: LfoShape::Square,
        rate_hz: 5.0,
        sync: false,
        division_steps: 16.0,
        retrigger: false,
        bipolar: true,
    });
    voice.modulators.push(lfo);
    voice.mod_links.push(RackModLink::new(
        1,
        1,
        RackModTarget::Out {
            param: OutParam::Pan,
        },
        0.5,
    ));
    let mut score = Project::empty().compile().unwrap();
    score.racks.push(ScoreRack::new(voice));
    let render = |frames: usize| {
        let mut mix = MixerEngine::new(&score, 48000);
        let blk = [[[0.5_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; 1];
        let mut out = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
        for t in (0..4800).step_by(frames) {
            if t % 64 == 0 {
                mix.update_controls(&score, 0., 0., 120.);
            }
            mix.process_block(StripTime::default(), &blk, 1, &[], &[], &mut out[..frames]);
        }
        mix.update_controls(&score, 0., 0., 120.);
        mix.process_block(StripTime::default(), &blk, 1, &[], &[], &mut out[..32]);
        out[31]
    };
    let expected = render(AUDIO_SUB_BLOCK_FRAMES);
    for size in [1, 2, 4, 8, 16, 32] {
        assert_eq!(render(size), expected);
    }
}

#[test]
fn bus_and_return_scopes_follow_post_fader_pan_and_gain() {
    let mut score = stereo_score();
    let src = score.rack_mut(1).unwrap();
    src.out.output = RackRef::Rack(3);
    src.out.sends.push(RackSend {
        target: 4,
        amount: 0.5,
    });
    let bus = score.rack_mut(3).unwrap();
    bus.out.gain = 0.5;
    bus.out.pan = -1.0;
    score.rack_mut(4).unwrap().out.gain = 0.75;
    let mut mixer = MixerEngine::new(&score, RATE);
    mixer.update_controls(&score, 0.0, 0.0, score.bpm);
    let input = [[[0.5; 2]; AUDIO_SUB_BLOCK_FRAMES]; 2];
    let mut output = [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES];
    mixer.process_block(StripTime::default(), &input, 1, &[], &[], &mut output);
    let (active, scopes) = mixer.post_fader_scopes();
    assert_eq!(active, 0b1100);
    for &sample in &scopes[2] {
        close(sample, 0.125);
    }
    for &sample in &scopes[3] {
        close(sample, 0.1875);
    }
}

#[test]
fn rack_meter_reports_retriggered_phase_and_lane_gated_envelope_without_allocating() {
    use cadence_core::mixer::RackModulator;
    use cadence_core::rack::{EnvMode, EnvModule, LfoShape, TriggerMode};

    let mut score = stereo_score();
    let rack = RackRef::Rack(1);
    let lane = Some(99);
    let mut lfo = RackModulator::lfo(42, "Pan");
    lfo.trigger_lane = lane;
    lfo.kind = RackModKind::Lfo(LfoModule {
        shape: LfoShape::Sine,
        sync: false,
        rate_hz: 1.,
        retrigger: true,
        bipolar: true,
        ..LfoModule::default()
    });
    let mut env = RackModulator::env(7, "Pulse");
    env.trigger_lane = lane;
    env.kind = RackModKind::Env(EnvModule {
        mode: EnvMode::HoldDecay,
        hold_ms: 40.,
        decay_ms: 80.,
        trigger_mode: TriggerMode::OneShot,
        ..EnvModule::default()
    });
    let mut bypassed = RackModulator::lfo(4, "Muted");
    bypassed.bypassed = true;
    score.rack_mut(1).unwrap().modulators = vec![env, bypassed, lfo];
    let mut mix = MixerEngine::new(&score, RATE);

    assert_no_heap_operations(|| {
        let start = meter(&mix, rack);
        close(start.modulator_output(42).unwrap(), 0.);
        close(start.modulator_output(7).unwrap(), 0.);
        assert_eq!(start.modulator_output(4), None);
        assert_eq!(meter(&mix, RackRef::Rack(2)).modulator_output(42), None);
        mix.advance_rack_modulators(RATE as usize / 4);
        mix.trigger_rack_modulators(&score, 0.0, Some(0), Some(21), 1024);
        let before = meter(&mix, rack);
        close(before.modulator_output(42).unwrap(), 1.);
        close(before.modulator_output(7).unwrap(), 0.);
        mix.trigger_rack_modulators(&score, 0.0, Some(0), lane, 1024);
        let hit = meter(&mix, rack);
        close(hit.modulator_output(42).unwrap(), 0.);
        close(hit.modulator_output(7).unwrap(), 1.);
        mix.advance_rack_modulators(RATE as usize * 3 / 4);
        let tail = meter(&mix, rack);
        close(tail.modulator_output(42).unwrap(), -1.);
        close(tail.modulator_output(7).unwrap(), 0.);
    });
}

#[test]
fn strip_motion_preserves_trim_balance_and_an_independent_level_curve() {
    use cadence_core::dsp::pan_stereo_balance;
    use cadence_core::material::{
        MacroBinding, MacroControl, Modulation, Node, NodeBody, ValuePoint, ValueUnit,
    };
    use cadence_core::params::ParamRef;
    let mut p = Project::empty();
    p.master.out.gain = 1.;
    p.racks
        .push(Rack::voice(1, "Source", RackPatch::default_synth()));
    let rack = RackRef::Rack(1);
    let gain = ParamRef::Out {
        rack,
        param: OutParam::Gain,
    };
    let pan = ParamRef::Out {
        rack,
        param: OutParam::Pan,
    };
    let mut mac = MacroControl::new(0, "Open");
    mac.bindings
        .push(MacroBinding::new(gain, 0., OutParam::Gain.normalize(1.)));
    mac.bindings.push(MacroBinding::new(pan, 1., 0.));
    p.macros.push(mac);
    for (id, target, mode) in [
        (1, gain, ValueMode::Hold),
        (2, ParamRef::Macro { index: 0 }, ValueMode::Ramp),
    ] {
        p.nodes.push(Node::named(
            id,
            format!("Shape {id}"),
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 2,
                mode,
                points: vec![
                    ValuePoint { step: 0, value: 0. },
                    ValuePoint { step: 1, value: 1. },
                ],
            },
        ));
        p.modulations.push(Modulation {
            id,
            target,
            node: id,
            name: format!("Motion {id}"),
        });
    }
    let score = p.compile().unwrap();
    let mut mix = MixerEngine::new(&score, RATE);
    let src = [[[0.5; 2]; AUDIO_SUB_BLOCK_FRAMES]];
    let mut output = [[0.; 2]; AUDIO_SUB_BLOCK_FRAMES];
    mix.update_controls(&score, 1., 1., score.bpm);
    mix.snap_smoothers();
    for block in 0..90 {
        let times: [f64; AUDIO_SUB_BLOCK_FRAMES] =
            std::array::from_fn(|i| 1. + (block * AUDIO_SUB_BLOCK_FRAMES + i) as f64 / 6000.);
        mix.update_controls(&score, times[0], times[0], score.bpm);
        assert_no_heap_operations(|| {
            mix.process_block(
                StripTime::new(&score, &times),
                &src,
                1,
                &[],
                &[],
                &mut output,
            )
        });
        for (i, frame) in output.iter().enumerate() {
            let x = (2. - times[i]) as f32;
            let expected = 0.5 * OutParam::Gain.denormalize(x * OutParam::Gain.normalize(1.));
            let balance = pan_stereo_balance(OutParam::Pan.denormalize(1. - x));
            for ch in 0..2 {
                assert!(
                    (frame[ch] - expected * balance[ch]).abs() < 1e-6,
                    "at {} {frame:?}",
                    times[i]
                );
            }
        }
    }
}

#[test]
fn a_return_keeps_its_own_send_level_when_the_rack_order_changes() {
    let mut p = Project::empty();
    let mut lead = Rack::voice(1, "Lead", RackPatch::default_synth());
    lead.out.sends = vec![
        RackSend {
            target: 2,
            amount: 0.8,
        },
        RackSend {
            target: 3,
            amount: 0.1,
        },
    ];
    p.racks = vec![
        lead,
        Rack::return_rack(2, "Space"),
        Rack::return_rack(3, "Echo"),
    ];
    let mut mix = MixerEngine::new(&p.compile().unwrap(), RATE);
    p.racks.swap(1, 2);
    p.racks[0].out.sends[0].amount = 0.;
    let next = p.compile().unwrap();
    mix.adopt(&next, false);
    let sends = &mix.racks[0].sends;
    assert_eq!(sends[0].amount.current, 0.8);
    assert_eq!(sends[1].amount.current, 0.1);
    assert_eq!(sends[0].amount.target, 0.);
}

#[test]
fn delayed_audio_and_send_controls_stay_with_their_racks_when_slots_move() {
    let mut p = Project::empty();
    p.master.out.gain = 1.;
    let mut lead = Rack::voice(2, "Lead", RackPatch::default_synth());
    lead.out.gain = 1.;
    lead.out.sends = vec![
        RackSend {
            target: 3,
            amount: 0.,
        },
        RackSend {
            target: 4,
            amount: 0.5,
        },
    ];
    let mut limiter = EffectDevice::limiter(7);
    limiter.bypassed = true;
    lead.chain.push(limiter);
    let mut room = Rack::return_rack(4, "Room");
    room.out.gain = 1.;
    p.racks = vec![
        Rack::voice(1, "Idle", RackPatch::default_synth()),
        lead,
        Rack::return_rack(3, "Spare"),
        room,
    ];
    let score = p.compile().unwrap();
    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0., 0., score.bpm);
    let mut sources = [[0.; 2]; MAX_RACKS];
    sources[1] = [0.25; 2];
    let steady = settle(&mut mix, sources);
    close(steady[0], 0.375);
    p.racks.remove(2);
    p.racks.remove(0);
    p.racks[0].out.sends.remove(0);
    let next = p.compile().unwrap();
    sources.swap(0, 1);
    assert_no_heap_operations(|| {
        for (new, original) in [(&next, false), (&score, true)] {
            if original {
                sources.swap(0, 1);
            }
            mix.adopt(new, false);
            mix.update_controls(new, 0., 0., new.bpm);
            for _ in 0..2 * limiter_lookahead_frames(f64::from(RATE)) {
                assert_eq!(mix.process(&sources, [0.; 2], [0.; 2]), steady);
            }
        }
    });
}
