use super::*;
use cadence_core::mixer::{
    Channel, ChannelKind, ChannelSend, ChorusPatch, DelayPatch, DrivePatch, Duck, EffectDevice,
    EffectKind, EqPatch, Mixer, MixerAutomation, MixerBreakpoint, ReverbPatch,
};
use cadence_core::music::{EndRule, TimeSignature};
use cadence_core::rack::RackPatch;
use cadence_core::score::{ScoreInstrument, ValueMode};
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

fn score_inst(id: u64, name: &str, channel: u64) -> ScoreInstrument {
    let mut inst = ScoreInstrument {
        id,
        name: name.into(),
        rack: RackPatch::default_synth(),
        compiled_zones: Vec::new(),
        channel,
    };
    inst.compile_zones().expect("compile zones");
    inst
}

fn build_mixer_score(bars: usize, mixer: Mixer, instruments: Vec<ScoreInstrument>) -> ScoreWindow {
    let steps = bars * 16;
    let score = ScoreWindow {
        title: String::new(),
        bpm: 120.0,
        time_signature: TimeSignature::COMMON,
        root_midi: 60,
        scale: vec![0, 2, 4, 5, 7, 9, 11],
        bars,
        end_rule: EndRule::Loop,
        live_window: None,
        instruments,
        mixer,
        events: Vec::new(),
        step_ranges: vec![(0, 0); steps],
        step_bpm: Vec::new(),
        locks: Vec::new(),
        mod_lanes: Vec::new(),
        required_instrument_ids: Vec::new(),
    };
    score.validate().expect("valid mixer test score");
    score
}

fn stereo_score() -> ScoreWindow {
    let mut mixer = Mixer::default();
    mixer.master.strip.gain = 1.0;
    mixer.channels = vec![
        Channel::new(1, ChannelKind::Audio, "Lead"),
        Channel::new(2, ChannelKind::Audio, "Bass"),
        Channel::new(3, ChannelKind::Group, "Music"),
        Channel::new(4, ChannelKind::Return, "Echo"),
    ];
    build_mixer_score(
        4,
        mixer,
        vec![score_inst(1, "Lead", 1), score_inst(2, "Bass", 2)],
    )
}

fn meter(mixer: &MixerEngine, channel: ChannelRef) -> ChannelMeter {
    mixer
        .meters()
        .find(|m| m.channel == channel)
        .expect("channel meter")
}

fn settle(mixer: &mut MixerEngine, sources: [[f32; 2]; MAX_INSTRUMENTS]) -> [f32; 2] {
    let mut out = [0.0; 2];
    for _ in 0..4000 {
        out = mixer.process(&sources, [0.0; 2], [0.0; 2]);
    }
    out
}

#[test]
fn audio_channel_gain_pan_group_routing_and_master_metering() {
    let mut score = stereo_score();
    score.mixer.channel_mut(1).unwrap().strip.gain = 0.5;
    score.mixer.channel_mut(1).unwrap().strip.pan = -0.5;
    score.mixer.channel_mut(1).unwrap().output = ChannelRef::Channel(3);
    score.mixer.channel_mut(3).unwrap().strip.gain = 0.8;

    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);

    let mut sources = [[0.0; 2]; MAX_INSTRUMENTS];
    sources[0] = [1.0, 1.0];
    let out = settle(&mut mix, sources);
    // Unity-normalized equal-power stereo balance at pan = -0.5 -> L = 1.0, R = tan(pi/8) = sqrt(2) - 1.
    let [pl, pr] = cadence_core::dsp::pan_stereo_balance(-0.5);
    assert_eq!(pl, 1.0);
    close(out[0], 0.5 * 0.8);
    close(out[1], 0.5 * pr * 0.8);
    close(meter(&mix, ChannelRef::Channel(1)).output_peak[0], 0.5);
    close(meter(&mix, ChannelRef::Channel(3)).output_peak[0], 0.4);
    close(meter(&mix, ChannelRef::Master).output_peak[0], 0.4);
}

#[test]
fn channel_mute_solo_and_return_wet_only_isolation() {
    let mut score = stereo_score();
    score.mixer.channel_mut(1).unwrap().sends.push(ChannelSend {
        target: 4,
        amount: 0.5,
        pre_fader: false,
    });
    // Solo channel 1 -> silences channel 2
    score
        .mixer
        .flags
        .set_channel_solo(ChannelRef::Channel(1), true)
        .unwrap();
    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);

    let mut sources = [[0.0; 2]; MAX_INSTRUMENTS];
    sources[0] = [0.4, 0.4];
    sources[1] = [0.6, 0.6];
    let out = settle(&mut mix, sources);
    // Channel 1 dry (0.4) + return 4 (0.4 * 0.5 = 0.2) = 0.6; Channel 2 muted by solo.
    close(out[0], 0.6);

    // Solo return 4 -> wet-only monitoring!
    score
        .mixer
        .flags
        .set_channel_solo(ChannelRef::Channel(4), true)
        .unwrap();
    mix.adopt(&score, true);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    let wet = settle(&mut mix, sources);
    close(wet[0], 0.2);
}

#[test]
fn sidechain_ducking_attenuates_target_channel_and_recovers() {
    let mut score = stereo_score();
    score.mixer.ducks.push(Duck {
        id: 1,
        name: "Kick Pump".into(),
        source_lane: 7,
        target: ChannelRef::Channel(2),
        depth: 0.8,
        recovery_ms: 80.0,
    });
    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    let mut sources = [[0.0; 2]; MAX_INSTRUMENTS];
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
fn mixer_automation_ramps_channel_gain_and_device_parameters() {
    let mut score = stereo_score();
    let mut delay = EffectDevice::delay(10);
    delay.kind = EffectKind::Delay(DelayPatch {
        steps: 2.0,
        feedback: 0.0,
        mix: 0.0,
        ..DelayPatch::default()
    });
    score.mixer.channel_mut(1).unwrap().inserts.push(delay);
    score.mixer.automations.push(MixerAutomation {
        target: MixerParamTarget::Channel {
            channel: ChannelRef::Channel(1),
            param: ChannelParam::Gain,
        },
        mode: ValueMode::Ramp,
        points: vec![
            MixerBreakpoint {
                step: 0,
                value: 0.0,
            },
            MixerBreakpoint {
                step: 4,
                value: 1.0,
            },
        ],
    });
    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 2.0, 2.0, score.bpm);
    let mut sources = [[0.0; 2]; MAX_INSTRUMENTS];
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
fn reverb_delay_eq_chorus_and_drive_inserts_process_audio_cleanly() {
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
    score.mixer.channel_mut(1).unwrap().inserts = vec![eq, chorus, drive, verb];

    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);

    let mut stereo_diff = 0.0_f64;
    let mut peak = 0.0_f32;
    assert_no_heap_operations(|| {
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
        for i in 0..4800 {
            let mut sources = [[0.0; 2]; MAX_INSTRUMENTS];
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
    let tail = mix.process(&[[0.0; 2]; MAX_INSTRUMENTS], [0.0; 2], [0.0; 2]);
    assert!(tail[0].abs() + tail[1].abs() > 1e-5, "reverb tail active");
}

#[test]
fn filter_and_compressor_inserts_process_with_zero_allocations() {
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
    score.mixer.channel_mut(1).unwrap().inserts = vec![flt];
    score.mixer.master.inserts = vec![cmp];
    score.mixer.automations.push(MixerAutomation {
        target: MixerParamTarget::Device {
            device_id: 21,
            param: cadence_core::mixer::EffectParam::Cutoff,
        },
        mode: ValueMode::Ramp,
        points: vec![
            MixerBreakpoint {
                step: 0,
                value: 0.15,
            },
            MixerBreakpoint {
                step: 4,
                value: 0.85,
            },
        ],
    });

    let mut mix = MixerEngine::new(&score, RATE);
    let mut peak = 0.0_f32;
    assert_no_heap_operations(|| {
        for i in 0..4800 {
            if i % 64 == 0 {
                let pos = (i as f64 / 4800.0) * 4.0;
                mix.update_controls(&score, pos, pos, score.bpm);
            }
            let x = (std::f64::consts::TAU * 220.0 * i as f64 / RATE as f64).sin() as f32 * 0.8;
            let mut sources = [[0.0; 2]; MAX_INSTRUMENTS];
            sources[0] = [x, x];
            let out = mix.process(&sources, [0.0; 2], [0.0; 2]);
            assert!(out[0].is_finite() && out[1].is_finite());
            peak = peak.max(out[0].abs());
        }
    });
    assert!(peak > 0.05 && peak < 2.0, "peak={peak}");
}

#[test]
fn limiter_insert_processes_zero_alloc_enforces_ceiling_and_reports_gr_meter() {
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
    score.mixer.master.inserts = vec![lim];

    let mut mix = MixerEngine::new(&score, RATE);
    let mut peak = 0.0_f32;
    let mut max_gr = 0.0_f32;
    assert_no_heap_operations(|| {
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
        for i in 0..4800 {
            let x = (std::f64::consts::TAU * 330.0 * i as f64 / RATE as f64).sin() as f32 * 0.9;
            let mut sources = [[0.0; 2]; MAX_INSTRUMENTS];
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
fn prepared_effect_handoff_topological_groups_muted_return_solo_preview_and_pdc() {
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
    score.mixer.channel_mut(4).unwrap().inserts.push(delay);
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

    // 2. Reverse-ordered chained groups (Group B before Group A: Audio -> A -> B -> Master).
    let mut chained = stereo_score();
    chained.mixer.channels = vec![
        Channel::new(1, ChannelKind::Audio, "Lead"),
        Channel::new(10, ChannelKind::Group, "OuterBus"),
        Channel::new(11, ChannelKind::Group, "InnerBus"),
    ];
    chained.mixer.channel_mut(1).unwrap().output = ChannelRef::Channel(11);
    chained.mixer.channel_mut(11).unwrap().output = ChannelRef::Channel(10);
    chained.mixer.channel_mut(11).unwrap().strip.gain = 0.5;
    chained.mixer.channel_mut(10).unwrap().strip.gain = 0.5;
    let mut cmix = MixerEngine::new(&chained, RATE);
    cmix.update_controls(&chained, 0.0, 0.0, chained.bpm);
    let mut sources = [[0.0; 2]; MAX_INSTRUMENTS];
    sources[0] = [0.8, 0.8];
    let out = settle(&mut cmix, sources);
    close(out[0], 0.2);

    // 3. Muted soloed return does not silence dry mix, and Master mute does not silence preview.
    let mut mscore = stereo_score();
    mscore
        .mixer
        .flags
        .set_channel_solo(ChannelRef::Channel(4), true)
        .unwrap();
    mscore
        .mixer
        .flags
        .set_channel_muted(ChannelRef::Channel(4), true)
        .unwrap();
    let mut mmix = MixerEngine::new(&mscore, RATE);
    mmix.update_controls(&mscore, 0.0, 0.0, mscore.bpm);
    let dry_out = settle(&mut mmix, sources);
    close(dry_out[0], 0.8);

    mscore
        .mixer
        .flags
        .set_channel_muted(ChannelRef::Master, true)
        .unwrap();
    mmix.adopt(&mscore, false);
    mmix.update_controls(&mscore, 0.0, 0.0, mscore.bpm);
    let audition_out = mmix.process(&sources, [0.35, -0.35], [0.0; 2]);
    close(audition_out[0], 0.35);
    close(audition_out[1], -0.35);

    // 4. Parallel Limiter PDC aligns impulse arrival across limited and dry channels.
    let mut pdc_score = stereo_score();
    pdc_score
        .mixer
        .channel_mut(1)
        .unwrap()
        .inserts
        .push(EffectDevice::limiter(55));
    let mut pmix = MixerEngine::new(&pdc_score, RATE);
    pmix.update_controls(&pdc_score, 0.0, 0.0, pdc_score.bpm);
    pmix.snap_smoothers();
    let mut peak_ch1 = None;
    let mut peak_ch2 = None;
    for frame in 0..256 {
        let mut s = [[0.0; 2]; MAX_INSTRUMENTS];
        if frame == 0 {
            s[0] = [0.25, 0.0]; // Left = limited channel 1
            s[1] = [0.0, 0.25]; // Right = dry channel 2 (PDC compensated!)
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
        "PDC must align parallel Limiter and dry channels to exact same frame: {peak_ch1:?} vs {peak_ch2:?}"
    );
    assert_eq!(peak_ch1, Some(limiter_lookahead_frames(f64::from(RATE))));
}

#[test]
fn float_metering_distinguishes_hot_headroom_from_digital_clipping_and_holds_gr() {
    use cadence_core::dsp::db_to_lin;
    use cadence_core::mixer::{CompressorPatch, LimiterPatch};

    let hot_lin = db_to_lin(4.0); // ~1.585 (+4 dBFS internal float signal)

    // 1. Hot internal channel (+4 dBFS pre-fader) attenuated by its fader -> channel is `hot`, NOT `clipped`; Master is clean!
    let mut score = stereo_score();
    score.mixer.channel_mut(1).unwrap().strip.gain = 0.4; // attenuates +4 dBFS -> ~0.634 (-4 dBFS)
    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.snap_smoothers();

    let mut sources = [[0.0; 2]; MAX_INSTRUMENTS];
    sources[0] = [hot_lin, hot_lin * 0.9];
    let out = settle(&mut mix, sources);
    assert!(out[0] < 0.7 && out[0] > 0.6);

    let ch1 = meter(&mix, ChannelRef::Channel(1));
    let mst = meter(&mix, ChannelRef::Master);
    assert!(
        ch1.hot,
        "internal channel above 0 dBFS must latch hot=true: {ch1:?}"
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

    // 2. Hot internal channel routed at unity into Master with Master Limiter (-1 dBFS ceiling):
    //    channel is hot & unclipped, Master is hot (pre-limiter > 0 dBFS) & unclipped (post-limiter <= 1.0)!
    let mut lim_score = stereo_score();
    let comp_id = 61_u64;
    let lim_id = 62_u64;
    lim_score
        .mixer
        .channel_mut(1)
        .unwrap()
        .inserts
        .push(EffectDevice {
            id: comp_id,
            name: "Ch Comp".into(),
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
    lim_score.mixer.master.inserts.push(EffectDevice {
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
        let mut s = [[0.0; 2]; MAX_INSTRUMENTS];
        s[0] = [x, x];
        let y = lmix.process(&s, [0.0; 2], [0.0; 2]);
        assert!(y[0].abs() <= 1.0 && y[1].abs() <= 1.0);
    }
    let lch1 = meter(&lmix, ChannelRef::Channel(1));
    let lmst = meter(&lmix, ChannelRef::Master);
    assert!(lch1.hot && !lch1.clipped, "hot limited ch1: {lch1:?}");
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
    let silence = [[0.0; 2]; MAX_INSTRUMENTS];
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

    // 3. Master post-fader > 1.0 sets `clipped = true` on Master (while internal channel remains `clipped = false`).
    let clip_score = stereo_score();
    let mut cmix = MixerEngine::new(&clip_score, RATE);
    cmix.update_controls(&clip_score, 0.0, 0.0, clip_score.bpm);
    cmix.snap_smoothers();
    let mut hot_src = [[0.0; 2]; MAX_INSTRUMENTS];
    hot_src[0] = [hot_lin, hot_lin];
    settle(&mut cmix, hot_src);
    let c_ch1 = meter(&cmix, ChannelRef::Channel(1));
    let c_mst = meter(&cmix, ChannelRef::Master);
    assert!(c_ch1.hot && !c_ch1.clipped, "ch1 unclipped: {c_ch1:?}");
    assert!(
        c_mst.clipped && c_mst.output_peak_hold[0] > 1.5,
        "master post-fader > 1.0 must set clipped=true: {c_mst:?}"
    );

    // 4. Non-finite input sets `clipped = true` while keeping output finite.
    let nan_score = stereo_score();
    let mut nmix = MixerEngine::new(&nan_score, RATE);
    nmix.update_controls(&nan_score, 0.0, 0.0, nan_score.bpm);
    let mut nan_src = [[0.0; 2]; MAX_INSTRUMENTS];
    nan_src[0] = [f32::NAN, 0.25];
    let nan_out = nmix.process(&nan_src, [0.0; 2], [0.0; 2]);
    assert!(nan_out[0].is_finite() && nan_out[1].is_finite());
    let n_ch1 = meter(&nmix, ChannelRef::Channel(1));
    assert!(
        n_ch1.clipped,
        "non-finite input must set clipped=true: {n_ch1:?}"
    );
}

#[test]
fn group_to_group_chained_routing_pdc_and_mute_solo_ancestry() {
    use cadence_core::mixer::LimiterPatch;

    // Topology:
    //   ch1 (Audio) -> ch3 (Group A, gain 0.5) -> ch4 (Group B, gain 0.5) -> Master
    //   ch2 (Audio) -> Master (direct parallel path)
    // Put ch4 BEFORE ch3 in `channels` to prove topological ordering does not depend on vec order!
    let mut mixer = Mixer::default();
    mixer.master.strip.gain = 1.0;
    let mut ch1 = Channel::new(1, ChannelKind::Audio, "Drum");
    ch1.strip.gain = 1.0;
    ch1.output = ChannelRef::Channel(3);
    let mut ch2 = Channel::new(2, ChannelKind::Audio, "Direct");
    ch2.strip.gain = 1.0;
    ch2.output = ChannelRef::Master;
    let mut grp_b = Channel::new(4, ChannelKind::Group, "MasterSub");
    grp_b.strip.gain = 0.5;
    grp_b.output = ChannelRef::Master;
    let mut grp_a = Channel::new(3, ChannelKind::Group, "DrumsBus");
    grp_a.strip.gain = 0.5;
    grp_a.output = ChannelRef::Channel(4);
    mixer.channels = vec![ch1, ch2, grp_b, grp_a];
    let score = build_mixer_score(
        4,
        mixer,
        vec![score_inst(1, "Drum", 1), score_inst(2, "Direct", 2)],
    );
    let mut engine = MixerEngine::new(&score, RATE);
    engine.update_controls(&score, 0.0, 0.0, score.bpm);
    engine.snap_smoothers();

    // 1. Chained gain: 1.0 * 0.5 (Group A) * 0.5 (Group B) = 0.25 with zero heap ops!
    let mut src = [[0.0; 2]; MAX_INSTRUMENTS];
    src[0] = [0.8, 0.8];
    let mut out = [0.0; 2];
    assert_no_heap_operations(|| {
        for _ in 0..256 {
            out = engine.process(&src, [0.0; 2], [0.0; 2]);
        }
    });
    close(out[0], 0.2);
    close(out[1], 0.2);

    // 2. Mute on ancestor Group B silences ch1 while leaving ch2 untouched.
    let mut muted_score = score.clone();
    muted_score
        .mixer
        .flags
        .set_channel_muted(ChannelRef::Channel(4), true)
        .unwrap();
    engine.adopt(&muted_score, true);
    engine.update_controls(&muted_score, 0.0, 0.0, muted_score.bpm);
    engine.snap_smoothers();
    src[0] = [0.8, 0.8];
    src[1] = [0.3, 0.3];
    let muted_out = settle(&mut engine, src);
    close(muted_out[0], 0.3);

    // 3. Solo on ancestor Group B passes ch1 through Group A -> Group B and mutes ch2.
    let mut solo_score = score.clone();
    solo_score
        .mixer
        .flags
        .set_channel_solo(ChannelRef::Channel(4), true)
        .unwrap();
    engine.adopt(&solo_score, true);
    engine.update_controls(&solo_score, 0.0, 0.0, solo_score.bpm);
    engine.snap_smoothers();
    let solo_out = settle(&mut engine, src);
    close(solo_out[0], 0.2);

    // 4. Chained PDC: put a Limiter on Group A AND a Limiter on Group B (2x lookahead),
    // verify an impulse fed simultaneously into ch1 (via Group A -> Group B) and ch2 (direct)
    // lands on the EXACT same Master output frame!
    let mut pdc_score = score.clone();
    for id in [3u64, 4u64] {
        let ch = pdc_score
            .mixer
            .channels
            .iter_mut()
            .find(|c| c.id == id)
            .unwrap();
        ch.strip.gain = 1.0;
        ch.inserts.push(EffectDevice {
            id: 47 + id,
            name: format!("Lim {id}"),
            bypassed: false,
            kind: EffectKind::Limiter(LimiterPatch::default()),
        });
    }
    pdc_score.validate().unwrap();
    let mut pdc_eng = MixerEngine::new(&pdc_score, RATE);
    pdc_eng.update_controls(&pdc_score, 0.0, 0.0, pdc_score.bpm);
    pdc_eng.snap_smoothers();

    let mut ch1_peak_idx = None;
    let mut ch2_peak_idx = None;
    let lookahead = limiter_lookahead_frames(f64::from(RATE));
    // Measure ch1 (through Group A + Group B limiters) impulse arrival frame
    for i in 0..(lookahead * 4) {
        let mut s = [[0.0; 2]; MAX_INSTRUMENTS];
        if i == 0 {
            s[0] = [0.25, 0.25];
        }
        let y = pdc_eng.process(&s, [0.0; 2], [0.0; 2]);
        if ch1_peak_idx.is_none() && y[0].abs() > 0.1 {
            ch1_peak_idx = Some(i);
        }
    }
    // Reset and measure ch2 (direct path, compensated by PDC!) impulse arrival frame
    let mut pdc_eng2 = MixerEngine::new(&pdc_score, RATE);
    pdc_eng2.update_controls(&pdc_score, 0.0, 0.0, pdc_score.bpm);
    pdc_eng2.snap_smoothers();
    for i in 0..(lookahead * 4) {
        let mut s = [[0.0; 2]; MAX_INSTRUMENTS];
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
        "chained Group A + Group B limiters must delay by 2x lookahead"
    );
    assert_eq!(
        ch2_peak_idx, ch1_peak_idx,
        "direct path PDC must align exactly with chained Group A -> Group B latency"
    );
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
    score.mixer.channel_mut(1).unwrap().inserts = vec![drive, delay];
    score.mixer.automations.push(MixerAutomation {
        target: MixerParamTarget::Device {
            device_id: 201,
            param: EffectParam::DelayMode,
        },
        mode: ValueMode::Hold,
        points: vec![
            MixerBreakpoint {
                step: 0,
                value: 1.0, // Stereo
            },
            MixerBreakpoint {
                step: 2,
                value: 0.0, // PingPong
            },
        ],
    });
    score.mixer.automations.push(MixerAutomation {
        target: MixerParamTarget::Device {
            device_id: 202,
            param: EffectParam::DriveMode,
        },
        mode: ValueMode::Hold,
        points: vec![
            MixerBreakpoint {
                step: 0,
                value: 0.5, // HardClip
            },
            MixerBreakpoint {
                step: 2,
                value: 1.0, // Fold
            },
        ],
    });

    let mut mix = MixerEngine::new(&score, RATE);
    let mut sources = [[0.0; 2]; MAX_INSTRUMENTS];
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
fn fader_headroom_boost_channel_gain_scale_and_automated_macro_sweep() {
    use cadence_core::dsp::{db_to_lin, norm_to_channel_gain, MAX_CHANNEL_GAIN};
    use cadence_core::eval::compile_execution_plan;
    use cadence_core::graph::{
        BusRole, BusSpec, CurveClock, CurveDomain, CurvePoint, CurveSpec, InPort, MacroSpec,
        NodeBody, OutPort, ParamId, Project as GraphProject, SegmentShape,
    };
    use cadence_core::rack::VcoModule;

    // 1. +6 dB boost doubles internal 32-bit float bus cleanly: Audio & Group are `hot` (never `clipped`),
    //    Master only sets `clipped` when Master post-fader output exceeds 1.0!
    let mut score = stereo_score();
    score.mixer.channel_mut(1).unwrap().strip.gain = MAX_CHANNEL_GAIN; // +6.02 dB (2.0x)
    score.mixer.channel_mut(1).unwrap().output = ChannelRef::Channel(3); // -> Group 3
    score.mixer.channel_mut(3).unwrap().strip.gain = 1.0;
    score.mixer.master.strip.gain = 0.5; // brings 1.6 cleanly back to 0.8 at DAC!
    score.validate().unwrap();

    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    let mut sources = [[0.0; 2]; MAX_INSTRUMENTS];
    sources[0] = [0.8, 0.8];
    let out_tamed = settle(&mut mix, sources);
    close(out_tamed[0], 0.8);
    let m_ch1 = meter(&mix, ChannelRef::Channel(1));
    let m_grp = meter(&mix, ChannelRef::Channel(3));
    let m_mst = meter(&mix, ChannelRef::Master);
    close(m_ch1.output_peak[0], 1.6);
    assert!(
        m_ch1.hot && !m_ch1.clipped,
        "boosted Audio strip must be hot, not clipped"
    );
    close(m_grp.output_peak[0], 1.6);
    assert!(
        m_grp.hot && !m_grp.clipped,
        "hot Group bus must be hot, not clipped"
    );
    assert!(
        m_mst.hot && !m_mst.clipped,
        "tamed Master (in 1.6, out 0.8) must be hot, not clipped"
    );

    // Push Master to unity -> Master post-fader 1.6 > 1.0 fires `clipped`!
    score.mixer.master.strip.gain = 1.0;
    mix.adopt(&score, true);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    let out_hot = settle(&mut mix, sources);
    close(out_hot[0], 1.6);
    assert!(meter(&mix, ChannelRef::Master).clipped);

    // 2. ChannelGainScale multiplies a boosted +3 dB channel smoothly without clamping at 1.0!
    let mut scaled_score = stereo_score();
    let boost_3db = db_to_lin(3.0);
    scaled_score.mixer.channel_mut(1).unwrap().strip.gain = boost_3db;
    scaled_score.mixer.automations.push(MixerAutomation {
        target: MixerParamTarget::ChannelGainScale {
            channel: ChannelRef::Channel(1),
        },
        mode: ValueMode::Hold,
        points: vec![
            MixerBreakpoint {
                step: 0,
                value: 0.9,
            },
            MixerBreakpoint {
                step: 4,
                value: 0.5,
            },
        ],
    });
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

    // 3. Automated Project Macro targeting Bus Gain compiles and sweeps 0.0 -> +6.02 dB
    //    with zero RT allocations!
    let mut proj = GraphProject::new("MacroSweep");
    let sec = proj.start_section;
    let master_nid = proj.graph.master_bus_id().expect("master");
    if let Some(NodeBody::Section(s)) = proj.graph.node_mut(sec).map(|n| &mut n.body) {
        s.bars = 1;
    }
    let vco = proj
        .graph
        .insert_node("Lead", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let lead_bus = proj
        .graph
        .insert_node(
            "LeadBus",
            NodeBody::Bus(BusSpec {
                role: BusRole::Group,
                gain: 0.0,
                pan: 0.0,
                width: 1.0,
                duck_release_ms: 180.0,
                ..BusSpec::group()
            }),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (vco, OutPort::Out),
            (lead_bus, InPort::AudioIn),
            cadence_core::graph::WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (lead_bus, OutPort::Out),
            (master_nid, InPort::AudioIn),
            cadence_core::graph::WirePayload::signal_default(),
        )
        .unwrap();
    let ramp = proj
        .graph
        .insert_node(
            "FaderBoostRamp",
            NodeBody::Curve(CurveSpec {
                length_steps: 16,
                clock: CurveClock::Section,
                domain: CurveDomain::Unipolar,
                points: vec![
                    CurvePoint {
                        step_pos: 0.0,
                        value: 0.0,
                        shape: SegmentShape::Linear,
                    },
                    CurvePoint {
                        step_pos: 8.0,
                        value: 1.0,
                        shape: SegmentShape::Hold,
                    },
                ],
                seed: None,
            }),
        )
        .unwrap();
    let mac = proj
        .graph
        .insert_node(
            "Boost",
            NodeBody::Macro(MacroSpec {
                value: 0.0,
                bipolar: false,
            }),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (ramp, OutPort::Out),
            (mac, InPort::Param(ParamId(0))),
            cadence_core::graph::WirePayload::Signal {
                mode: cadence_core::graph::CombineMode::Set,
                amount: 1.0,
                range: None,
                curve: cadence_core::graph::WireCurve::Linear,
            },
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (mac, OutPort::Out),
            (lead_bus, InPort::Param(ParamId(0))),
            cadence_core::graph::WirePayload::Signal {
                mode: cadence_core::graph::CombineMode::Set,
                amount: 1.0,
                range: None,
                curve: cadence_core::graph::WireCurve::Linear,
            },
        )
        .unwrap();
    let macro_score = compile_execution_plan(&proj, RATE).unwrap().score;
    let mut macro_mix = MixerEngine::new(&macro_score, RATE);
    let inst_idx = 0usize;
    let mut macro_sources = [[0.0; 2]; MAX_INSTRUMENTS];
    macro_sources[inst_idx] = [0.5, 0.5];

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
    // Account for Audio channel routing through Group (if any) in demo project: verify exact 2x ratio!
    let ratio = out_peak[0] / out_mid[0].max(1e-6);
    assert!(
        (ratio - (norm_to_channel_gain(1.0) / norm_to_channel_gain(0.75))).abs() < 0.02,
        "automated Macro norm 0.75 -> 1.0 must double channel gain (+6.02 dB): mid={}, peak={}, ratio={ratio}",
        out_mid[0],
        out_peak[0]
    );
}

#[test]
fn aux_sends_are_post_fader_pre_strip_pan_so_opposite_panned_returns_never_cancel() {
    // Hard-right Audio channel (+1.0 pan) sending at unity to a hard-left Return (-1.0 pan)
    // must deliver dry signal strictly on R and full-strength wet Return strictly on L,
    // while preserving stereo spread and respecting channel fader attenuation & mute.
    let mut score = stereo_score();
    // Silence channel 2 so only channel 1 + return 4 are active.
    score.mixer.channel_mut(2).unwrap().strip.gain = 0.0;
    {
        let ch1 = score.mixer.channel_mut(1).unwrap();
        ch1.output = ChannelRef::Master;
        ch1.strip.gain = 0.5;
        ch1.strip.pan = 1.0; // hard right dry
        ch1.sends = vec![ChannelSend {
            target: 4,
            amount: 1.0,
            pre_fader: false,
        }];
    }
    {
        let ret = score.mixer.channel_mut(4).unwrap();
        ret.strip.gain = 1.0;
        ret.strip.pan = -1.0; // hard left return
        ret.inserts.clear();
    }

    let mut mix = MixerEngine::new(&score, RATE);
    let mut sources = [[0.0; 2]; MAX_INSTRUMENTS];
    // Centered mono-like stereo source [0.4, 0.4] at fader 0.5 -> dry R = 0.2, return L = 0.2!
    sources[0] = [0.4, 0.4];
    let mut out = [0.0; 2];
    for _ in 0..4000 {
        out = mix.process(&sources, [0.0; 2], [0.0; 2]);
    }
    assert!(
        (out[0] - 0.2).abs() < 0.01 && (out[1] - 0.2).abs() < 0.01,
        "hard-right channel -> hard-left return must stay balanced at [0.2, 0.2], got {out:?}"
    );

    // Stereo source [0.6, 0.2] into centered Return (pan 0.0) keeps full stereo L/R image!
    score.mixer.channel_mut(4).unwrap().strip.pan = 0.0;
    score.mixer.channel_mut(1).unwrap().strip.gain = 1.0;
    score.mixer.channel_mut(1).unwrap().strip.pan = 1.0;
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
    base.mixer
        .channel_mut(1)
        .unwrap()
        .inserts
        .push(EffectDevice::delay(device_id));
    let mut mix = MixerEngine::new(&base, RATE);
    assert_eq!(mix.allocated_effect_count(), 1);

    // Pre-build one ScoreWindow, one PreparedEffect, and one pre-sized retirement queue
    // per EffectKindTag strictly off the RT thread.
    let mut swaps: Vec<(ScoreWindow, Vec<PreparedEffect>, Vec<ActiveEffect>)> = EffectKindTag::ALL
        .iter()
        .map(|&tag| {
            let mut s = stereo_score();
            s.mixer
                .channel_mut(1)
                .unwrap()
                .inserts
                .push(tag.default_device(device_id));
            let prep = prepare_effects_for_score(&s, RATE);
            (s, prep, Vec::with_capacity(MAX_EFFECT_DEVICES))
        })
        .collect();

    let mut sources = [[0.0_f32; 2]; MAX_INSTRUMENTS];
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
        score.mixer.channel_mut(1).unwrap().strip.pan = -0.65;
        score.mixer.channel_mut(1).unwrap().sends = vec![ChannelSend {
            target: 4,
            amount: 0.75,
            pre_fader: false,
        }];
        score.validate().unwrap();

        let mut mix = MixerEngine::new(&score, sr);
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
        mix.snap_smoothers();

        // Cached pan weights must match pan_stereo_balance immediately after snap_smoothers.
        let slot1 = MAX_INSTRUMENTS;
        assert_eq!(
            mix.channels[slot1].cached_pan_lr,
            pan_stereo_balance(-0.65),
            "sr={sr}: cached pan weights out of sync after snap"
        );

        let mut sources = [[0.0_f32; 2]; MAX_INSTRUMENTS];
        sources[0] = [0.5, 0.5];
        let y_panned = mix.process(&sources, [0.0; 2], [0.0; 2]);
        let [pl, pr] = pan_stereo_balance(-0.65);
        // Channel 1 + Return 4 (amount 0.75, pre-pan) both route to Master.
        close(y_panned[0], 0.5 * pl + 0.5 * 0.75);
        close(y_panned[1], 0.5 * pr + 0.5 * 0.75);

        // Return pan and send amount back to 0.0: smooth_step_f32 must settle to exact 0.0
        // (zero subnormal stall) and refresh cached_pan_lr back to [1.0, 1.0].
        score.mixer.channel_mut(1).unwrap().strip.pan = 0.0;
        score.mixer.channel_mut(1).unwrap().sends[0].amount = 0.0;
        mix.adopt(&score, false);
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
        let settle_frames = (f64::from(sr) * 0.15) as usize;
        for _ in 0..settle_frames {
            let _ = mix.process(&sources, [0.0; 2], [0.0; 2]);
        }
        assert_eq!(
            mix.channels[slot1].pan, 0.0,
            "sr={sr}: channel pan stalled in subnormals"
        );
        assert_eq!(
            mix.channels[slot1].cached_pan_lr,
            [1.0, 1.0],
            "sr={sr}: cached pan weights did not reset to unity"
        );
        assert_eq!(
            mix.channels[slot1].sends[0].amount, 0.0,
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
        //    Ch1 (with Limiter, sends L impulse) + Ch2 (dry, sends R impulse) -> Return 4 -> Master.
        //    Verify BOTH impulses arrive on the exact same frame inside Return 4 (wet-only) AND at Master!
        let mut score = stereo_score();
        score
            .mixer
            .channel_mut(1)
            .unwrap()
            .inserts
            .push(EffectDevice {
                id: 501,
                name: "Ch1 Limiter".into(),
                bypassed: false,
                kind: EffectKind::Limiter(LimiterPatch::default()),
            });
        score.mixer.channel_mut(1).unwrap().sends = vec![ChannelSend {
            target: 4,
            amount: 1.0,
            pre_fader: false,
        }];
        score.mixer.channel_mut(2).unwrap().sends = vec![ChannelSend {
            target: 4,
            amount: 1.0,
            pre_fader: false,
        }];
        // Solo Return 4 to inspect Return bus output in isolation.
        score
            .mixer
            .flags
            .set_channel_solo(ChannelRef::Channel(4), true)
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
                let mut s = [[0.0; 2]; MAX_INSTRUMENTS];
                if frame == 0 {
                    s[0] = [0.25, 0.0]; // Ch1 (limited) on Left
                    s[1] = [0.0, 0.25]; // Ch2 (dry, send-PDC aligned) on Right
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

        // 2. Full Master mix + Ch2 routed through Group 3 (main pdc_delay=0, send pdc_delay=lookahead)
        //    and Return 4 ALSO carrying a Limiter (total latency = 2 * lookahead).
        //    Dry Ch1, Dry Ch2 (via Group), and Return (Ch1 + Ch2) must all land on exact frame `2 * lookahead`!
        let mut full_score = stereo_score();
        full_score
            .mixer
            .channel_mut(1)
            .unwrap()
            .inserts
            .push(EffectDevice {
                id: 502,
                name: "Ch1 Lim".into(),
                bypassed: false,
                kind: EffectKind::Limiter(LimiterPatch::default()),
            });
        full_score.mixer.channel_mut(1).unwrap().sends = vec![ChannelSend {
            target: 4,
            amount: 0.5,
            pre_fader: false,
        }];
        full_score.mixer.channel_mut(2).unwrap().output = ChannelRef::Channel(3);
        full_score.mixer.channel_mut(2).unwrap().sends = vec![ChannelSend {
            target: 4,
            amount: 0.5,
            pre_fader: false,
        }];
        full_score
            .mixer
            .channel_mut(4)
            .unwrap()
            .inserts
            .push(EffectDevice {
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
                let mut s = [[0.0; 2]; MAX_INSTRUMENTS];
                if frame == 0 {
                    s[0] = [0.2, 0.0]; // Ch1 (dry 0.2 + ret 0.1 = 0.3 on L)
                    s[1] = [0.0, 0.2]; // Ch2 (dry 0.2 via Group + ret 0.1 = 0.3 on R)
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
            "sr={sr}: Ch1 dry + wet must coalesce into a single Master impulse: {master_peaks_l:?}"
        );
        assert_eq!(
            master_peaks_r.len(),
            1,
            "sr={sr}: Ch2 (Group) dry + wet must coalesce into a single Master impulse: {master_peaks_r:?}"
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

        // 1. Channel 2 (target) carries a Limiter (`lookahead` frames), while Channel 1 (sidechain
        //    kick source) has no inserts (so Ch1 receives `pdc_delay = lookahead`).
        //    Triggering part 7 on frame 0 with a Kick impulse on Ch1 Left and steady tone on Ch2 Right
        //    must align the Kick arrival frame and the first Duck attenuation frame identically!
        let mut score = stereo_score();
        score
            .mixer
            .channel_mut(2)
            .unwrap()
            .inserts
            .push(EffectDevice {
                id: 601,
                name: "Bass Limiter".into(),
                bypassed: false,
                kind: EffectKind::Limiter(LimiterPatch::default()),
            });
        score.mixer.ducks.push(Duck {
            id: 1,
            name: "Kick Pump".into(),
            source_lane: 7,
            target: ChannelRef::Channel(2),
            depth: 0.8,
            recovery_ms: 80.0,
        });
        score.validate().unwrap();

        let mut mix = MixerEngine::new(&score, sr);
        mix.update_controls(&score, 0.0, 0.0, score.bpm);
        mix.snap_smoothers();
        assert_eq!(mix.total_output_latency_frames(), lookahead);

        // Warm up Channel 2's Limiter with steady 0.25 DC on Right so steady-state output is 0.25.
        let mut steady = [[0.0; 2]; MAX_INSTRUMENTS];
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
            "sr={sr}: Duck must attenuate target channel strongly: min={min_duck_level}"
        );

        // 2. Master duck with Limiters on both Ch1 and Master -> `total_output_latency = 2 * lookahead`.
        let mut master_score = stereo_score();
        master_score
            .mixer
            .channel_mut(1)
            .unwrap()
            .inserts
            .push(EffectDevice {
                id: 602,
                name: "Ch1 Lim".into(),
                bypassed: false,
                kind: EffectKind::Limiter(LimiterPatch::default()),
            });
        master_score.mixer.master.inserts.push(EffectDevice {
            id: 603,
            name: "Master Lim".into(),
            bypassed: false,
            kind: EffectKind::Limiter(LimiterPatch::default()),
        });
        master_score.mixer.ducks.push(Duck {
            id: 2,
            name: "Master Pump".into(),
            source_lane: 9,
            target: ChannelRef::Master,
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
            "sr={sr}: Master duck must align with cumulative max_master_in + master_insert_lat"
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

    let mut sources = [[0.0; 2]; MAX_INSTRUMENTS];
    sources[0] = [0.7, 0.4];

    // 1. strip_out + preview > 1.0 latches Master clipped & output peaks while input_peak stays at bus sum.
    let mut out_preview = [0.0; 2];
    assert_no_heap_operations(|| {
        out_preview = mix.process(&sources, [0.5, 0.1], [0.0; 2]);
    });
    close(out_preview[0], 1.2);
    close(out_preview[1], 0.5);
    let m_prev = meter(&mix, ChannelRef::Master);
    let r_prev = mix
        .render_channel_meters()
        .find(|m| m.channel == ChannelRef::Master)
        .expect("master render meter");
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
    let m_mon = meter(&mix, ChannelRef::Master);
    let r_mon = mix
        .render_channel_meters()
        .find(|m| m.channel == ChannelRef::Master)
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
        let m = meter(&mix, ChannelRef::Master);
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
        .set_channel_muted(ChannelRef::Master, true)
        .unwrap();
    mix.adopt(&score, false);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.clear_meters(None);
    sources[0] = [0.8, 0.8];
    let muted_clean = mix.process(&sources, [0.35, -0.25], [0.25, 0.15]);
    close(muted_clean[0], 0.6);
    close(muted_clean[1], -0.1);
    let m_muted_clean = meter(&mix, ChannelRef::Master);
    close(m_muted_clean.output_peak[0], 0.6);
    close(m_muted_clean.output_peak[1], 0.1);
    assert!(
        !m_muted_clean.clipped,
        "muted Master with preview + monitor <= 1.0 must stay unclipped: {m_muted_clean:?}"
    );

    let muted_clip = mix.process(&sources, [0.7, 0.3], [0.55, 0.2]);
    close(muted_clip[0], 1.25);
    close(muted_clip[1], 0.5);
    let m_muted_clip = meter(&mix, ChannelRef::Master);
    close(m_muted_clip.output_peak[0], 1.25);
    close(m_muted_clip.output_peak_hold[0], 1.25);
    assert!(
        m_muted_clip.hot && m_muted_clip.clipped,
        "muted Master with preview + monitor > 1.0 must latch clipped: {m_muted_clip:?}"
    );

    // 5. Master inserts do not process preview or monitor, yet Master clip metering still
    //    catches post-limiter strip_out + monitor > 1.0.
    let mut lim_score = stereo_score();
    lim_score.mixer.master.inserts.push(EffectDevice {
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
        !meter(&lmix, ChannelRef::Master).clipped,
        "Master Limiter at -6 dB must keep strip-only output unclipped"
    );
    let combined = lmix.process(&sources, [0.0; 2], [0.7, 0.0]);
    assert!(
        combined[0] > 1.15,
        "monitor must sum after Master Limiter without being limited: {combined:?}"
    );
    let m_lim = meter(&lmix, ChannelRef::Master);
    assert!(
        m_lim.clipped && m_lim.output_peak[0] > 1.15,
        "Master clip metering must catch limited strip + monitor > 1.0: {m_lim:?}"
    );
}

#[test]
fn muted_channel_preserves_input_metering_drains_inserts_and_wakes_cleanly() {
    use cadence_core::mixer::{DelayMode, DelayPatch};
    let mut score = stereo_score();
    score.mixer.channel_mut(1).unwrap().inserts = vec![
        EffectDevice {
            id: 801,
            name: "Delay".into(),
            bypassed: false,
            kind: EffectKind::Delay(DelayPatch {
                mode: DelayMode::Stereo,
                steps: 0.25,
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
        .set_channel_muted(ChannelRef::Channel(1), true)
        .unwrap();

    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.snap_smoothers();

    // 1. Muted channel receiving signal still reports live input meter peaks while outputting 0.0.
    let mut src_block = vec![[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_INSTRUMENTS];
    src_block[0].fill([0.6, -0.4]);
    let mut mask0 = InstMask::EMPTY;
    mask0.set(0);
    let mut out = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
    mix.process_block(&src_block, mask0, &[], &[], &mut out);
    assert!(
        out.iter().all(|&f| f == [0.0, 0.0]),
        "muted channel must output silence"
    );
    let m = meter(&mix, ChannelRef::Channel(1));
    assert!(
        m.input_peak[0] > 0.55 && m.input_peak[1] > 0.35 && m.output_peak == [0.0, 0.0],
        "muted channel must preserve live input metering: {m:?}"
    );

    // 2. Un-mute, excite Delay+Reverb, then mute and let inserts drain silently to quiet;
    //    un-muting again must produce zero stale audio burst.
    score
        .mixer
        .flags
        .set_channel_muted(ChannelRef::Channel(1), false)
        .unwrap();
    mix.adopt(&score, false);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    for _ in 0..8 {
        mix.process_block(&src_block, mask0, &[], &[], &mut out);
    }

    score
        .mixer
        .flags
        .set_channel_muted(ChannelRef::Channel(1), true)
        .unwrap();
    mix.adopt(&score, false);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    // Drain ~4s while muted (more than enough for 0.4s reverb + 0.5-fb delay).
    let silent = vec![[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_INSTRUMENTS];
    for _ in 0..((RATE as usize * 4) / AUDIO_SUB_BLOCK_FRAMES) {
        mix.process_block(&src_block, mask0, &[], &[], &mut out);
        assert!(out.iter().all(|&f| f == [0.0, 0.0]));
    }

    // Un-mute with silent input: inserts must be fully drained (zero stale tail burst).
    score
        .mixer
        .flags
        .set_channel_muted(ChannelRef::Channel(1), false)
        .unwrap();
    mix.adopt(&score, false);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.process_block(&silent, InstMask::EMPTY, &[], &[], &mut out);
    let max_stale = out
        .iter()
        .fold(0.0_f32, |acc, &[l, r]| acc.max(l.abs()).max(r.abs()));
    assert!(
        max_stale < 1e-6,
        "muted insert draining must prevent stale bursts on un-mute, got {max_stale}"
    );
}

#[test]
fn silent_channel_sleeping_preserves_delay_reverb_limiter_tails_and_gr_stats() {
    use cadence_core::mixer::{DelayMode, DelayPatch, LimiterPatch};
    let mut score = stereo_score();
    score.mixer.channel_mut(1).unwrap().inserts = vec![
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
    score.mixer.master.inserts.push(EffectDevice {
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

    // Feed a short loud burst on channel 1, then feed silence for 5 seconds.
    let mut burst = vec![[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_INSTRUMENTS];
    for (i, dst) in burst[0].iter_mut().enumerate() {
        let x = (i as f32 * 0.2).sin() * 0.9;
        *dst = [x, -x];
    }
    let silent = vec![[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_INSTRUMENTS];
    let mut out = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
    let mut mask0 = InstMask::EMPTY;
    mask0.set(0);

    mix.process_block(&burst, mask0, &[], &[], &mut out);

    // Confirm delayed echoes & reverb tail remain audible well past the 62.5 ms first echo.
    let mut echo_peak = 0.0_f32;
    let total_silent_blocks = (RATE as usize * 5) / AUDIO_SUB_BLOCK_FRAMES;
    for blk in 0..total_silent_blocks {
        mix.process_block(&silent, InstMask::EMPTY, &[], &[], &mut out);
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
    score.mixer.channel_mut(1).unwrap().inserts = vec![EffectDevice {
        id: 902,
        name: "Reverb".into(),
        bypassed: false,
        kind: EffectKind::Reverb(ReverbPatch {
            decay_seconds: 1.5,
            mix: 0.8,
            ..ReverbPatch::default()
        }),
    }];
    score.mixer.channel_mut(2).unwrap().inserts = vec![EffectDevice {
        id: 901,
        name: "Delay".into(),
        bypassed: false,
        kind: EffectKind::Delay(DelayPatch {
            mode: DelayMode::Stereo,
            steps: 0.25, // ~1500 frames @ 48 kHz, 120 BPM
            feedback: 0.6,
            mix: 1.0,
        }),
    }];

    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.snap_smoothers();

    // Excite Reverb (Ch1) and Delay (Ch2) so both carry active tails.
    let mut burst = vec![[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_INSTRUMENTS];
    burst[0].fill([0.8, -0.8]);
    burst[1].fill([0.8, -0.8]);
    let silent = vec![[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_INSTRUMENTS];
    let mut out = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
    let mut mask01 = InstMask::EMPTY;
    mask01.set(0);
    mask01.set(1);
    for _ in 0..4 {
        mix.process_block(&burst, mask01, &[], &[], &mut out);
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

    // Feed silence: replaced Reverb (Ch1) must emit zero stale tail while untouched Delay (Ch2)
    // continues emitting its scheduled echoes cleanly.
    let mut echo_peak = 0.0_f32;
    for _ in 0..64 {
        mix.process_block(&silent, InstMask::EMPTY, &[], &[], &mut out);
        for &[l, r] in &out {
            echo_peak = echo_peak.max(l.abs()).max(r.abs());
        }
    }
    let ch1_meter = meter(&mix, ChannelRef::Channel(1));
    assert!(
        ch1_meter.output_peak_hold[0] == 0.0 && ch1_meter.output_peak_hold[1] == 0.0,
        "replaced Reverb channel must emit zero stale tail, got {ch1_meter:?}"
    );
    assert!(
        echo_peak > 0.05,
        "untouched Delay must still emit echoes after sibling replacement (peak={echo_peak})"
    );
}

#[test]
fn muted_insert_chain_latches_clipped_on_non_finite_sample() {
    let mut score = stereo_score();
    score
        .mixer
        .flags
        .set_channel_muted(ChannelRef::Channel(1), true)
        .unwrap();
    let ch = score.mixer.channel_mut(1).unwrap();
    ch.inserts.push(EffectDevice {
        id: 701,
        name: "Drive".into(),
        bypassed: false,
        kind: EffectKind::Drive(DrivePatch::default()),
    });

    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.snap_smoothers();

    // Direct `run_inserts_block` must report `any_non_finite = true` and sanitize output.
    let mut block = [[f32::NAN, 0.25]; 8];
    let mut gr_scratch = [0.0_f32; AUDIO_SUB_BLOCK_FRAMES];
    let inserts = mix.channels[MAX_INSTRUMENTS].inserts;
    let non_finite = run_inserts_block(
        inserts,
        &mut mix.effects,
        &mut block,
        1024,
        0.999,
        &mut gr_scratch,
    );
    assert!(
        non_finite,
        "run_inserts_block must report non-finite samples"
    );
    assert!(
        block.iter().all(|f| f[0].is_finite() && f[1].is_finite()),
        "run_inserts_block must sanitize non-finite frames"
    );

    // Full muted channel processing with a non-finite source must latch `meter.clipped`.
    let mut src = [[0.0; 2]; MAX_INSTRUMENTS];
    src[0] = [f32::NAN, 0.0];
    let out = mix.process(&src, [0.0; 2], [0.0; 2]);
    assert!(out[0].is_finite() && out[1].is_finite());
    let m = meter(&mix, ChannelRef::Channel(1));
    assert!(
        m.clipped,
        "muted channel receiving non-finite sample must latch clipped"
    );
}

#[test]
fn channel_meters_measure_stereo_correlation_independent_lr_rms_and_pre_fader_sends() {
    // 1. Verify stereo correlation & independent L/R RMS across mono, asymmetric, quadrature,
    //    antiphase, and silent blocks with zero heap allocations on the audio path.
    let mut score = stereo_score();
    let mut mix = MixerEngine::new(&score, RATE);
    mix.update_controls(&score, 0.0, 0.0, score.bpm);
    mix.snap_smoothers();

    let mut mask0 = InstMask::EMPTY;
    mask0.set(0);
    let mut out = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
    let mut blk = vec![[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_INSTRUMENTS];
    let silent = vec![[[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_INSTRUMENTS];
    let blocks_400ms = ((RATE as usize * 2) / 5) / AUDIO_SUB_BLOCK_FRAMES;
    let freq = 200.0_f32 * std::f32::consts::TAU / RATE as f32;

    // 1a. In-phase center mono -> correlation ≈ +1.0, L RMS ≈ R RMS.
    assert_no_heap_operations(|| {
        for b in 0..blocks_400ms {
            let base = b * AUDIO_SUB_BLOCK_FRAMES;
            for (i, dst) in blk[0].iter_mut().enumerate() {
                let s = ((base + i) as f32 * freq).sin() * 0.5;
                *dst = [s, s];
            }
            mix.process_block(&blk, mask0, &[], &[], &mut out);
        }
    });
    let m_mono = meter(&mix, ChannelRef::Channel(1));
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

    // 1b. Asymmetric L/R amplitudes -> independent L/R RMS preserves 4:1 ratio.
    for b in 0..(blocks_400ms * 4) {
        let base = b * AUDIO_SUB_BLOCK_FRAMES;
        for (i, dst) in blk[0].iter_mut().enumerate() {
            let s = ((base + i) as f32 * freq).sin();
            *dst = [s * 0.8, s * 0.2];
        }
        mix.process_block(&blk, mask0, &[], &[], &mut out);
    }
    let m_asym = meter(&mix, ChannelRef::Channel(1));
    let lr_ratio = m_asym.output_rms[0] / m_asym.output_rms[1].max(1e-6);
    assert!(
        (lr_ratio - 4.0).abs() < 0.2,
        "asymmetric L/R RMS must track independent channel energy (ratio={lr_ratio:.3}, rms={:?})",
        m_asym.output_rms
    );

    // 1c. Quadrature (sin / cos) -> correlation ≈ 0.0.
    for b in 0..(blocks_400ms * 5) {
        let base = b * AUDIO_SUB_BLOCK_FRAMES;
        for (i, dst) in blk[0].iter_mut().enumerate() {
            let phase = (base + i) as f32 * freq;
            *dst = [phase.sin() * 0.5, phase.cos() * 0.5];
        }
        mix.process_block(&blk, mask0, &[], &[], &mut out);
    }
    let m_quad = meter(&mix, ChannelRef::Channel(1));
    assert!(
        m_quad.stereo_correlation.abs() < 0.05,
        "quadrature stereo must yield correlation ≈ 0.0, got {}",
        m_quad.stereo_correlation
    );

    // 1d. Antiphase (L = -R) -> correlation ≈ -1.0.
    for b in 0..(blocks_400ms * 5) {
        let base = b * AUDIO_SUB_BLOCK_FRAMES;
        for (i, dst) in blk[0].iter_mut().enumerate() {
            let s = ((base + i) as f32 * freq).sin() * 0.5;
            *dst = [s, -s];
        }
        mix.process_block(&blk, mask0, &[], &[], &mut out);
    }
    let m_anti = meter(&mix, ChannelRef::Channel(1));
    assert!(
        m_anti.stereo_correlation < -0.99,
        "antiphase stereo must yield correlation ≈ -1.0, got {}",
        m_anti.stereo_correlation
    );

    // 1e. Prolonged silence settles RMS and correlation cleanly to exact 0.0.
    for _ in 0..((RATE as usize * 8) / AUDIO_SUB_BLOCK_FRAMES) {
        mix.process_block(&silent, InstMask::EMPTY, &[], &[], &mut out);
    }
    let m_silent = meter(&mix, ChannelRef::Channel(1));
    assert_eq!(m_silent.output_rms, [0.0, 0.0]);
    assert_eq!(m_silent.stereo_correlation, 0.0);

    // 2. Verify true pre-fader vs post-fader send behavior when channel fader gain == 0.0.
    //    Channel 1 (`Lead`) -> Channel 4 (`Echo` Return).
    score.mixer.channel_mut(1).unwrap().strip.gain = 0.0;
    score.mixer.channel_mut(1).unwrap().sends = vec![ChannelSend {
        target: 4,
        amount: 1.0,
        pre_fader: true,
    }];
    let mut mix_pre = MixerEngine::new(&score, RATE);
    mix_pre.update_controls(&score, 0.0, 0.0, score.bpm);
    mix_pre.snap_smoothers();

    for (i, dst) in blk[0].iter_mut().enumerate() {
        let s = (i as f32 * freq).sin() * 0.6;
        *dst = [s, s];
    }
    let mut pre_peak = 0.0_f32;
    assert_no_heap_operations(|| {
        for _ in 0..8 {
            mix_pre.process_block(&blk, mask0, &[], &[], &mut out);
            for &[l, r] in &out {
                pre_peak = pre_peak.max(l.abs()).max(r.abs());
            }
        }
    });
    let pre_ret = meter(&mix_pre, ChannelRef::Channel(4));
    assert!(
        pre_peak > 0.3 && pre_ret.output_peak[0] > 0.3,
        "pre-fader send must drive Return even with channel fader at 0.0 (peak={pre_peak}, ret={:?})",
        pre_ret.output_peak
    );

    // Now flip to post-fader with channel fader still at 0.0 -> Return and Master must stay silent.
    score.mixer.channel_mut(1).unwrap().sends[0].pre_fader = false;
    let mut mix_post = MixerEngine::new(&score, RATE);
    mix_post.update_controls(&score, 0.0, 0.0, score.bpm);
    mix_post.snap_smoothers();
    let mut post_peak = 0.0_f32;
    for _ in 0..8 {
        mix_post.process_block(&blk, mask0, &[], &[], &mut out);
        for &[l, r] in &out {
            post_peak = post_peak.max(l.abs()).max(r.abs());
        }
    }
    assert!(
        post_peak < 1e-6,
        "post-fader send with channel fader at 0.0 must remain silent, got {post_peak}"
    );
}
