use super::{LivePlayer, Prepared};
use crate::voices::fixture::{
    first_heard, key, kit, racks, racks_with, short_zone, song, sound, sound_under, step_frames,
    write, zone_gone_after, BPM, LEAD, RATE,
};
use cadence_dsp::delay::{DelayMode, DelayPatch};
use cadence_dsp::reverb::ReverbPatch;
use cadence_id::{id, EffectId};
use cadence_music::note::Velocity;
use cadence_music::time::EndRule;
use cadence_playback::link::{Command, Meters, StereoLevel, Transport};
use cadence_playback::samples::SampleBank;
use cadence_playback::score::{Builder, Score, Span, Tempo};
use cadence_playback::sound::Sound;
use cadence_sound::instrument::{EnvModule, Instrument};
use cadence_sound::mixer::{
    EffectDevice, EffectKind, LiveFlags, Mixer, MixerName, ModKind, ModLink, ModTarget, Modulator,
    Rack, Strip, StripParam, StripRef,
};
use cadence_testkit::heap_probe::assert_no_heap_operations;
use std::sync::Arc;

const FX_DELAY: EffectId = id!(EffectId(10));
const FX_REVERB: EffectId = id!(EffectId(11));

fn named(text: &str) -> MixerName {
    MixerName::new(text).expect("valid mixer name")
}

fn peak(frames: &[[f32; 2]]) -> f32 {
    frames
        .iter()
        .map(|&[l, r]| l.abs().max(r.abs()))
        .fold(0.0_f32, f32::max)
}

fn max_sample_delta(frames: &[[f32; 2]]) -> f32 {
    frames
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).abs().max((w[1][1] - w[0][1]).abs()))
        .fold(0.0_f32, f32::max)
}

fn steps(count: f64) -> usize {
    (count * step_frames()).round() as usize
}

/// Builds a score whose lead rack has the given effects, gain, and live mute/solo flags.
fn lead_score(
    chain: Vec<EffectDevice>,
    gain: f32,
    flags: LiveFlags,
    note_at_zero: bool,
    long_release: bool,
) -> Score {
    let zone = if long_release {
        zone_gone_after(2_000.0)
    } else {
        short_zone()
    };
    let strip =
        Strip::new(named("Lead"), chain, Vec::new(), Vec::new(), gain, 0.0).expect("valid strip");
    let lead = Rack::new(
        LEAD,
        strip,
        Some(Instrument::of(zone)),
        StripRef::Master,
        Vec::new(),
    )
    .expect("valid rack");
    let other = Rack::playing(id!(RackId(2)), named("Kit"), kit());
    let mixer = Mixer::new(Strip::master(), vec![lead, other], Vec::new()).expect("valid mixer");
    let sound = Sound::new(mixer, flags, Arc::from([]), 4, Err).expect("valid sound");
    let mut score = song(sound);
    if note_at_zero {
        write(&mut score, 0, LEAD, 0.0, &[60]);
    }
    score.finish().expect("valid score")
}

fn prepared(score: Score) -> Prepared {
    Prepared::new(score, SampleBank::default(), RATE)
}

fn delay_effect(mix: f32) -> EffectDevice {
    EffectDevice::new(
        FX_DELAY,
        named("Delay"),
        false,
        EffectKind::Delay(DelayPatch {
            mode: DelayMode::Stereo,
            steps: 1.0,
            feedback: 0.65,
            mix,
            ..DelayPatch::default()
        }),
    )
    .expect("valid delay")
}

fn reverb_effect(mix: f32) -> EffectDevice {
    EffectDevice::new(
        FX_REVERB,
        named("Reverb"),
        false,
        EffectKind::Reverb(ReverbPatch {
            decay_seconds: 2.5,
            mix,
            ..ReverbPatch::default()
        }),
    )
    .expect("valid reverb")
}

#[test]
fn idle_live_player_without_score_renders_silence_and_advances_frames() {
    let mut player = LivePlayer::new(RATE);
    assert!(player.score().is_none());
    assert!(!player.is_playing());
    assert_eq!(player.frames(), 0);
    assert_eq!(player.latency(), 0);

    let mut buf = [[1.0_f32; 2]; 256];
    let first = player.render(&mut buf);
    assert!(buf.iter().all(|&f| f == [0.0, 0.0]));
    assert_eq!(first.frames, 256);
    assert_eq!(first.transport, Transport::default());
    assert_eq!(first.meters, Meters::SILENT);

    // Commands before any score arrives do not panic and preserve requested transport state.
    player.apply(Command::Seek(3));
    player.apply(Command::KeyDown {
        rack: LEAD,
        note: key(60),
        velocity: Velocity::DEFAULT,
    });
    player.apply(Command::KeyUp {
        rack: LEAD,
        note: key(60),
    });
    player.apply(Command::Silence);
    player.apply(Command::Play);

    let second = player.render(&mut buf);
    assert_eq!(second.frames, 512);
    assert_eq!(
        second.transport,
        Transport {
            playing: true,
            step: 3,
        }
    );
    assert_eq!(second.meters, Meters::SILENT);
}

#[test]
fn live_player_swap_apply_and_render_perform_zero_heap_operations() {
    let mut player = LivePlayer::new(RATE);
    let mut muted_flags = LiveFlags::default();
    muted_flags.set_strip_muted(StripRef::Rack(LEAD), true);

    let p0 = prepared(lead_score(
        vec![reverb_effect(0.5)],
        1.0,
        LiveFlags::default(),
        true,
        false,
    ));
    let p1 = prepared(lead_score(
        vec![reverb_effect(0.4), delay_effect(0.4)],
        0.8,
        LiveFlags::default(),
        true,
        false,
    ));
    let p2 = prepared(lead_score(
        vec![delay_effect(0.5)],
        0.9,
        muted_flags,
        true,
        false,
    ));
    let p3 = prepared(lead_score(
        Vec::new(),
        1.0,
        LiveFlags::default(),
        true,
        false,
    ));

    let mut returned: [Option<Prepared>; 4] = [None, None, None, None];
    let mut out = [[0.0_f32; 2]; 256];

    let (t1, t2, t3, t4) = assert_no_heap_operations(|| {
        returned[0] = player.swap(p0);
        player.apply(Command::Play);
        let t1 = player.render(&mut out);

        returned[1] = player.swap(p1);
        player.apply(Command::KeyDown {
            rack: LEAD,
            note: key(64),
            velocity: Velocity::DEFAULT,
        });
        let t2 = player.render(&mut out);

        returned[2] = player.swap(p2);
        player.apply(Command::KeyUp {
            rack: LEAD,
            note: key(64),
        });
        player.apply(Command::Seek(2));
        let t3 = player.render(&mut out);

        returned[3] = player.swap(p3);
        player.apply(Command::Silence);
        player.apply(Command::Stop);
        let t4 = player.render(&mut out);

        (t1, t2, t3, t4)
    });

    assert!(returned[0].is_none());
    assert!(returned[1].is_some());
    assert!(returned[2].is_some());
    assert!(returned[3].is_some());
    assert_eq!(t1.frames, 256);
    assert_eq!(t2.frames, 512);
    assert_eq!(t3.frames, 768);
    assert_eq!(t4.frames, 1024);
    assert!(t1.transport.playing);
    assert!(!t4.transport.playing);

    // Drop returned Prepared bundles outside the RT probe.
    drop(returned);
}

#[test]
fn reverb_and_delay_tails_ring_uninterrupted_across_live_score_swap() {
    let mut player = LivePlayer::new(RATE);
    let initial = prepared(lead_score(
        vec![delay_effect(0.6), reverb_effect(0.7)],
        1.0,
        LiveFlags::default(),
        false,
        false,
    ));
    assert!(player.swap(initial).is_none());

    // Strike a short note so the delay and reverb fill with energy, then release it.
    player.apply(Command::KeyDown {
        rack: LEAD,
        note: key(60),
        velocity: Velocity::DEFAULT,
    });
    let mut block = [[0.0_f32; 2]; 256];
    for _ in 0..8 {
        player.render(&mut block);
    }
    player.apply(Command::KeyUp {
        rack: LEAD,
        note: key(60),
    });
    // Wait until the dry synth envelope (20 ms release) has decayed while delay/reverb ring.
    for _ in 0..30 {
        player.render(&mut block);
    }
    let before_swap = block;
    assert!(
        peak(&before_swap) > 1e-3,
        "reverb/delay tail must still be ringing before swap (peak={})",
        peak(&before_swap)
    );

    // Swap in a fresh Prepared score (e.g. slight edit to delay mix, retaining both IDs).
    let edited = prepared(lead_score(
        vec![delay_effect(0.55), reverb_effect(0.7)],
        1.0,
        LiveFlags::default(),
        false,
        false,
    ));
    let old = player.swap(edited);
    assert!(old.is_some());

    let mut after_swap = [[0.0_f32; 2]; 256];
    let telemetry = player.render(&mut after_swap);
    assert!(
        peak(&after_swap) > 1e-3,
        "reverb/delay tail must keep ringing after swap (peak={})",
        peak(&after_swap)
    );
    assert!(
        !telemetry.meters.master().is_silent() && !telemetry.meters.rack(LEAD).is_silent(),
        "ringing tail must register on both rack and master meters"
    );

    // Continuity across the exact swap boundary (no sudden drop to zero).
    let boundary = [before_swap[255], after_swap[0]];
    let jump = max_sample_delta(&boundary);
    let typical = max_sample_delta(&before_swap);
    assert!(
        jump <= typical.max(0.05) * 4.0,
        "swap boundary should be continuous (jump={jump}, typical={typical})"
    );
    drop(old);
}

#[test]
fn live_mute_and_solo_fade_smoothly_across_score_swap_without_clicking() {
    // Test live rack mute, live unmute, live soloing another rack, and live master mute.
    for (label, mut_flags) in [
        ("rack mute", {
            let mut f = LiveFlags::default();
            f.set_strip_muted(StripRef::Rack(LEAD), true);
            f
        }),
        ("solo other rack", {
            let mut f = LiveFlags::default();
            f.set_rack_solo(id!(RackId(2)), true);
            f
        }),
        ("master mute", {
            let mut f = LiveFlags::default();
            f.set_strip_muted(StripRef::Master, true);
            f
        }),
    ] {
        let mut player = LivePlayer::new(RATE);
        let open = prepared(lead_score(
            Vec::new(),
            1.0,
            LiveFlags::default(),
            false,
            true,
        ));
        assert!(player.swap(open).is_none());

        // Hold a loud steady note until fully attacked.
        player.apply(Command::KeyDown {
            rack: LEAD,
            note: key(60),
            velocity: Velocity::DEFAULT,
        });
        let mut warmup = vec![[0.0_f32; 2]; 2_048];
        player.render(&mut warmup);
        let steady_peak = peak(&warmup[1_024..]);
        let steady_delta = max_sample_delta(&warmup[1_024..]);
        assert!(steady_peak > 0.05, "{label}: note must be audible");

        // Swap to muted/unsoloed state.
        let muted = prepared(lead_score(Vec::new(), 1.0, mut_flags, false, true));
        let old = player.swap(muted);
        assert!(old.is_some());

        // Render 4096 frames (~85 ms): first frames still sound and fade gradually down to 0.
        let mut fade = vec![[0.0_f32; 2]; 4_096];
        player.render(&mut fade);

        // First 64 frames must still carry substantial energy (proving it faded rather than
        // hard-gating on frame 0!).
        let early_peak = peak(&fade[..64]);
        assert!(
            early_peak > steady_peak * 0.5,
            "{label}: expected smooth fade-out, not immediate hard gate (early={early_peak}, steady={steady_peak})"
        );
        // No abrupt 1-sample cliff at the swap boundary or during the fade.
        let boundary = [warmup[warmup.len() - 1], fade[0]];
        let boundary_jump = max_sample_delta(&boundary);
        assert!(
            boundary_jump <= steady_delta * 2.0 + 0.02,
            "{label}: click at swap boundary (jump={boundary_jump}, steady_delta={steady_delta})"
        );
        // After ~85 ms (> 20× GLIDE_MS), output settles to exact silence.
        let mut after = [[0.0_f32; 2]; 256];
        let silent_tel = player.render(&mut after);
        assert_eq!(
            peak(&after),
            0.0,
            "{label}: muted output must settle to exact silence"
        );
        assert_eq!(
            silent_tel.meters.master(),
            StereoLevel::SILENT,
            "{label}: master meter must hit exact zero once muted"
        );

        // Swap back to open (unmute) while key is still held: must fade back in smoothly!
        let unmuted = prepared(lead_score(
            Vec::new(),
            1.0,
            LiveFlags::default(),
            false,
            true,
        ));
        let old2 = player.swap(unmuted);
        let mut fade_in = vec![[0.0_f32; 2]; 4_096];
        player.render(&mut fade_in);
        assert!(
            fade_in[0][0].abs().max(fade_in[0][1].abs()) < steady_peak * 0.1,
            "{label}: unmute must fade in from zero rather than jumping immediately"
        );
        assert!(
            peak(&fade_in[3_000..]) > steady_peak * 0.5,
            "{label}: unmute must restore full audible signal"
        );
        drop((old, old2));
    }
}

#[test]
fn hand_keys_play_release_and_silence_cleanly_with_envelope_modulation() {
    // Strip with an envelope modulator listening for notes through LEAD, pulling gain down
    // while any hand key is held and letting gain recover once released.
    let by = id!(ModulatorId(1));
    let env = ModKind::Env(EnvModule {
        attack_ms: 0.5,
        sustain: 1.0,
        release_ms: 15.0,
        ..EnvModule::default()
    });
    let modulator = Modulator::new(by, named("Env"), env, false, None).expect("valid mod");
    let link = ModLink::new(
        id!(LinkId(1)),
        by,
        ModTarget::Strip {
            param: StripParam::Gain,
        },
        -0.5,
    )
    .expect("valid link");
    let strip = Strip::new(
        named("Lead"),
        Vec::new(),
        vec![modulator],
        vec![link],
        1.0,
        0.0,
    )
    .expect("valid strip");
    let lead = Rack::new(
        LEAD,
        strip,
        Some(Instrument::of(short_zone())),
        StripRef::Master,
        Vec::new(),
    )
    .expect("valid rack");
    let mixer = Mixer::new(Strip::master(), vec![lead], Vec::new()).expect("valid mixer");
    let snd = Sound::new(mixer, LiveFlags::default(), Arc::from([]), 4, Err).expect("valid sound");
    let score = song(snd).finish().expect("valid score");

    let mut player = LivePlayer::new(RATE);
    assert!(player.swap(prepared(score)).is_none());

    // KeyDown plays immediately and lights up rack and master meters.
    player.apply(Command::KeyDown {
        rack: LEAD,
        note: key(60),
        velocity: Velocity::DEFAULT,
    });
    let mut buf = [[0.0_f32; 2]; 512];
    let held = player.render(&mut buf);
    assert!(peak(&buf) > 0.01, "held key must produce sound");
    assert!(!held.meters.master().is_silent());
    assert!(!held.meters.rack(LEAD).is_silent());
    assert!(held.meters.rack(LEAD).mono() > 0.01);

    // KeyUp releases the voice and the strip envelope modulator; after release tail, exact 0.0.
    player.apply(Command::KeyUp {
        rack: LEAD,
        note: key(60),
    });
    let mut tail = vec![[0.0_f32; 2]; 8_192];
    player.render(&mut tail);
    let mut settled = [[0.0_f32; 2]; 256];
    let silent = player.render(&mut settled);
    assert_eq!(peak(&settled), 0.0);
    assert_eq!(silent.meters, Meters::SILENT);

    // Command::Silence releases held keys even without matching KeyUp.
    player.apply(Command::KeyDown {
        rack: LEAD,
        note: key(64),
        velocity: Velocity::DEFAULT,
    });
    player.apply(Command::KeyDown {
        rack: LEAD,
        note: key(67),
        velocity: Velocity::DEFAULT,
    });
    let active = player.render(&mut buf);
    assert!(!active.meters.master().is_silent());

    player.apply(Command::Silence);
    player.render(&mut tail);
    let after_silence = player.render(&mut settled);
    assert_eq!(peak(&settled), 0.0);
    assert_eq!(after_silence.meters, Meters::SILENT);
}

#[test]
fn play_stop_and_seek_update_telemetry_transport_frames_and_meters() {
    let mut builder = song(sound(racks(), 4));
    write(&mut builder, 2, LEAD, 0.0, &[60]);
    let score = builder.finish().expect("valid score");

    let mut player = LivePlayer::new(RATE);
    assert!(player.swap(prepared(score)).is_none());

    // Stopped at step 0: silent, meters exact zero, frames still advance.
    let mut block = [[0.0_f32; 2]; 512];
    let t0 = player.render(&mut block);
    assert_eq!(
        t0.transport,
        Transport {
            playing: false,
            step: 0,
        }
    );
    assert_eq!(t0.frames, 512);
    assert_eq!(t0.meters, Meters::SILENT);

    // Seek directly to step 2 (where the note sits) and press Play.
    player.apply(Command::Seek(2));
    player.apply(Command::Play);
    let t1 = player.render(&mut block);
    assert_eq!(
        t1.transport,
        Transport {
            playing: true,
            step: 2,
        }
    );
    assert_eq!(t1.frames, 1024);
    assert!(first_heard(&block).is_some(), "note at step 2 must sound");
    assert!(!t1.meters.master().is_silent());
    assert!(!t1.meters.rack(LEAD).is_silent());

    // Advance into step 3.
    let mut rest_of_step = vec![[0.0_f32; 2]; steps(1.0)];
    let t2 = player.render(&mut rest_of_step);
    assert_eq!(
        t2.transport,
        Transport {
            playing: true,
            step: 3,
        }
    );
    assert_eq!(t2.frames, 1024 + rest_of_step.len() as u64);

    // Stop holds at step 3 and lets sounding voices decay back to exact silence.
    player.apply(Command::Stop);
    let mut drain = vec![[0.0_f32; 2]; 24_000];
    let t3 = player.render(&mut drain);
    assert_eq!(
        t3.transport,
        Transport {
            playing: false,
            step: 3,
        }
    );
    let t4 = player.render(&mut block);
    assert_eq!(t4.meters, Meters::SILENT);
    assert_eq!(t4.transport.step, 3);
    assert!(!t4.transport.playing);

    // Span::Live with stop_at stops automatically at that transport step.
    let live_score = Builder::new(
        Span::Live {
            from: 10,
            stop_at: Some(12),
        },
        4,
        Tempo::steady(BPM),
        sound(racks(), 4),
        [],
    )
    .expect("valid live builder")
    .finish()
    .expect("valid live score");
    let _old = player.swap(prepared(live_score));
    player.apply(Command::Seek(10));
    player.apply(Command::Play);
    let mut span_buf = vec![[0.0_f32; 2]; steps(3.0)];
    let stopped = player.render(&mut span_buf);
    assert_eq!(
        stopped.transport,
        Transport {
            playing: false,
            step: 12,
        }
    );
}

#[test]
fn live_swap_automatically_updates_voices_when_a_rack_is_removed() {
    let mut player = LivePlayer::new(RATE);
    let with_lead = song(sound_under(
        racks_with(Instrument::of(zone_gone_after(2_000.0))),
        LiveFlags::default(),
        4,
    ))
    .finish()
    .expect("valid score");
    assert!(player.swap(prepared(with_lead)).is_none());

    player.apply(Command::KeyDown {
        rack: LEAD,
        note: key(60),
        velocity: Velocity::DEFAULT,
    });
    let mut buf = [[0.0_f32; 2]; 512];
    let sounding = player.render(&mut buf);
    assert!(!sounding.meters.master().is_silent());

    // Swap in a mixer that no longer contains LEAD: Pool::rewritten stops its voice.
    let without_lead = Builder::new(
        Span::Song { end: EndRule::Loop },
        4,
        Tempo::steady(BPM),
        Sound::new(
            Mixer::new(Strip::master(), Vec::new(), Vec::new()).expect("empty mixer"),
            LiveFlags::default(),
            Arc::from([]),
            4,
            Err,
        )
        .expect("valid sound"),
        [],
    )
    .expect("valid builder")
    .finish()
    .expect("valid score");
    let _old = player.swap(prepared(without_lead));
    let silent = player.render(&mut buf);
    assert_eq!(peak(&buf), 0.0);
    assert_eq!(silent.meters, Meters::SILENT);
}

#[test]
fn hand_key_envelope_modulator_holds_while_key_is_down_and_releases_on_key_up() {
    // Rack 1 (LEAD) outputs to Master; Rack 2 (BUS) also hears notes through itself and has
    // an envelope modulator that pulls BUS gain down while a key is held on LEAD -> BUS.
    // Using LEAD directly with a long-release voice: while KeyDown is held, the envelope
    // stays at sustain=1.0 (pulling strip gain down by -0.5); after KeyUp, the envelope
    // releases and strip gain recovers while the long voice release still rings out!
    let by = id!(ModulatorId(1));
    let env = ModKind::Env(EnvModule {
        attack_ms: 0.5,
        sustain: 1.0,
        release_ms: 5.0,
        ..EnvModule::default()
    });
    let modulator = Modulator::new(by, named("Env"), env, false, None).expect("valid mod");
    let link = ModLink::new(
        id!(LinkId(1)),
        by,
        ModTarget::Strip {
            param: StripParam::Gain,
        },
        -0.5,
    )
    .expect("valid link");
    let strip = Strip::new(
        named("Lead"),
        Vec::new(),
        vec![modulator],
        vec![link],
        1.0,
        0.0,
    )
    .expect("valid strip");
    let lead = Rack::new(
        LEAD,
        strip,
        Some(Instrument::of(zone_gone_after(2_000.0))),
        StripRef::Master,
        Vec::new(),
    )
    .expect("valid rack");
    let mixer = Mixer::new(Strip::master(), vec![lead], Vec::new()).expect("valid mixer");
    let snd = Sound::new(mixer, LiveFlags::default(), Arc::from([]), 4, Err).expect("valid sound");
    let score = song(snd).finish().expect("valid score");

    let mut player = LivePlayer::new(RATE);
    assert!(player.swap(prepared(score)).is_none());

    player.apply(Command::KeyDown {
        rack: LEAD,
        note: key(60),
        velocity: Velocity::DEFAULT,
    });
    let mut held_buf = vec![[0.0_f32; 2]; 4_096];
    player.render(&mut held_buf);
    let while_held = peak(&held_buf[3_072..]);

    // Still holding key: envelope remains at sustain, level does not rise on its own.
    let mut still_held_buf = vec![[0.0_f32; 2]; 4_096];
    player.render(&mut still_held_buf);
    let still_held = peak(&still_held_buf[3_072..]);
    assert!(
        still_held <= while_held * 1.15,
        "envelope should remain held while key is down (while_held={while_held}, still_held={still_held})"
    );

    // Release key: 5 ms modulator envelope releases fast, restoring strip gain while the
    // 2000 ms voice release is still loud, so peak rises noticeably right after KeyUp.
    player.apply(Command::KeyUp {
        rack: LEAD,
        note: key(60),
    });
    let mut after_up = vec![[0.0_f32; 2]; 4_096];
    player.render(&mut after_up);
    let recovered = peak(&after_up[2_048..]);
    assert!(
        recovered > still_held * 1.5,
        "releasing hand key must release strip envelope modulator (still_held={still_held}, recovered={recovered})"
    );
}

#[test]
fn soloing_a_return_bus_still_meters_the_sending_rack_strip() {
    use cadence_sound::mixer::RackSend;

    let bus_id = id!(RackId(2));
    let lead = Rack::new(
        LEAD,
        Strip::new(named("Lead"), Vec::new(), Vec::new(), Vec::new(), 1.0, 0.0).unwrap(),
        Some(Instrument::of(short_zone())),
        StripRef::Master,
        vec![RackSend::new(bus_id, 0.75).unwrap()],
    )
    .unwrap();
    let bus = Rack::new(
        bus_id,
        Strip::new(named("Bus"), Vec::new(), Vec::new(), Vec::new(), 1.0, 0.0).unwrap(),
        None,
        StripRef::Master,
        Vec::new(),
    )
    .unwrap();
    let mixer = Mixer::new(Strip::master(), vec![lead, bus], Vec::new()).unwrap();
    let mut flags = LiveFlags::default();
    flags.set_rack_solo(bus_id, true);
    let snd = Sound::new(mixer, flags, Arc::from([]), 4, Err).unwrap();
    let score = song(snd).finish().unwrap();

    let mut player = LivePlayer::new(RATE);
    assert!(player.swap(prepared(score)).is_none());
    player.apply(Command::KeyDown {
        rack: LEAD,
        note: key(60),
        velocity: Velocity::DEFAULT,
    });
    let mut buf = [[0.0_f32; 2]; 512];
    let tel = player.render(&mut buf);
    assert!(
        !tel.meters.rack(LEAD).is_silent(),
        "rack feeding a soloed return bus must register on its strip meter"
    );
    assert!(!tel.meters.rack(bus_id).is_silent());
    assert!(!tel.meters.master().is_silent());
}
