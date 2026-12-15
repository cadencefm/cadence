//! The voices as whoever plays them sees them: what is heard, where, and for how long.

use super::fixture::{
    empty_song, key, kit, listen, lock, ms, now, on_key, played, rack, racks, racks_with, record,
    short_zone, slot, song, sound, sound_under, tones, zone_gone_after, zones, BPM, FIRST,
    HAT_OPEN, HAT_SHUT, HELD, KICK, KIT, LEAD, ROOM,
};
use super::{Now, Played, Pool, Watch, VOICES};
use crate::mixing::{Mixing, Playhead};
use crate::modular_voice::fixture::{
    adjust, build_zone, cable, default_synth_zone, dft_power, m, module, runaway_zone, sample,
    sampler, synthetic_sample,
};
use crate::modular_voice::Watched;
use cadence_dsp::osc::Waveform;
use cadence_dsp::rate::AUDIO_SUB_BLOCK_FRAMES;
use cadence_dsp::sampler_voice::SampleLoopMode;
use cadence_dsp::tempo::Bpm;
use cadence_id::{id, RackId, ZoneId};
use cadence_music::curve::ValueMode;
use cadence_playback::moving::Moving;
use cadence_playback::samples::SampleBank;
use cadence_playback::score::Lock;
use cadence_playback::score::Score;
use cadence_sound::control::{Control, InstrumentParam, MarkerRef};
use cadence_sound::instrument::KeyRange;
use cadence_sound::instrument::{
    ChokeGroup, InPort, Instrument, LfoModule, LfoShape, ModuleKind, ModuleParam, OutModule,
    PitchTracking, RackParam, SampleMarker, SamplerParams, VcaModule, VcoModule, VoiceMode, Zone,
    ZoneParam, MAX_ZONES,
};
use cadence_sound::mixer::{LiveFlags, StripRef};
use cadence_sound::sample::ModuleSampleKey;
use cadence_testkit::heap_probe::assert_no_heap_operations;
use std::sync::Arc;

const RATE: f64 = super::fixture::RATE;

fn pool() -> Pool {
    Pool::new(RATE)
}

/// A zone played one note at a time.
fn mono(mut zone: Zone, legato: bool) -> Zone {
    let voice = zone.playing().voice();
    let voice = voice.with_voice_mode(VoiceMode::Mono).with_legato(legato);
    zone.set_voice(voice);
    zone
}

/// A looping song of four steps with this instrument as the lead.
fn song_with(lead: Instrument) -> Score {
    song(sound(racks_with(lead), 4)).finish().unwrap()
}

/// A song whose lead's level is at rest over its first two steps and as low as it
/// goes over its last two.
fn song_that_fades() -> Score {
    let mut sound = sound(racks(), 4);
    let gain = RackParam::Gain;
    let (rest, low) = (gain.spec().normalize(0.0), gain.spec().normalize(-24.0));
    let fading = Moving::new(ValueMode::Hold, [rest, rest, low, low]).unwrap();
    let driven = sound.drive(LEAD, InstrumentParam::Rack { param: gain }, fading);
    driven.unwrap();
    song(sound).finish().unwrap()
}

/// The flags that mute one rack.
fn muted(rack: RackId) -> LiveFlags {
    let mut flags = LiveFlags::default();
    flags.set_strip_muted(StripRef::Rack(rack), true);
    flags
}

#[test]
fn a_note_of_the_score_is_heard_on_its_rack_and_its_scope_until_it_ends() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let mut pool = pool();
    assert_eq!(pool.sounding(), 0);
    pool.play(&now(&score, &bank), &played(&score, LEAD, &tones(&[60])));
    assert_eq!(pool.sounding(), 1);

    let heard = listen(&mut pool, &score, ms(50.0));
    assert!(heard.rack(&score, LEAD) > 0.01);
    assert!(heard.scope(&score, LEAD) > 0.01);
    assert_eq!(
        (heard.rack(&score, KIT), heard.scope(&score, KIT)),
        (0.0, 0.0)
    );
    assert_eq!((heard.rack(&score, ROOM), heard.preview), (0.0, 0.0));

    // A step at 120 is an eighth of a second, a note is held for three quarters of
    // its step, and the zone is gone 20 ms after.
    assert_eq!(pool.sounding(), 1);
    listen(&mut pool, &score, ms(400.0));
    assert_eq!(pool.sounding(), 0);
    let after = listen(&mut pool, &score, ms(10.0));
    assert_eq!(after.rack(&score, LEAD), 0.0);
}

#[test]
fn a_chord_sounds_a_voice_for_each_tone() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let mut pool = pool();
    pool.play(
        &now(&score, &bank),
        &played(&score, LEAD, &tones(&[60, 64, 67])),
    );
    assert_eq!(pool.sounding(), 3);
}

#[test]
fn a_note_on_a_rack_that_cannot_play_sounds_nothing() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let mut pool = pool();
    let at = now(&score, &bank);
    pool.play(&at, &played(&score, ROOM, &tones(&[60])));
    pool.key_down(&at, ROOM, key(60), 1.0, 1);
    pool.hit(&at, ROOM, key(60), 1.0, 1, HELD);
    pool.audition(&at, ROOM, key(60), 1.0, 1, HELD);
    // No zone of the kit answers to middle C.
    pool.hit(&at, KIT, key(60), 1.0, 1, HELD);
    assert_eq!(pool.sounding(), 0);
    assert!(!pool.is_auditioning());
}

#[test]
fn a_note_plays_every_zone_of_the_fullest_instrument_that_answers_it_without_the_heap() {
    let layers = (0..MAX_ZONES).map(|_| short_zone());
    let score = song_with(zones(layers));
    let bank = SampleBank::default();
    let chord = tones(&[60]);
    let mut pool = pool();
    let mut block = super::Block::new();
    let mut loudest = 0.0_f32;
    assert_no_heap_operations(|| {
        pool.play(&now(&score, &bank), &played(&score, LEAD, &chord));
        pool.render(score.sound(), &bank, 64, &mut block, None);
        let sound = block.sound(slot(&score, LEAD)).unwrap_or(&[]);
        loudest = sound
            .iter()
            .fold(0.0, |most, frame| most.max(frame[0].abs()));
    });
    assert_eq!(pool.sounding(), MAX_ZONES);
    assert!(loudest > 0.0);
}

#[test]
fn a_note_hit_by_hand_is_held_however_short_it_is_asked_to_be() {
    // A note held a quarter of a millisecond is let go a quarter of the way up its
    // 1 ms attack, and is heard far quieter than one held through it.
    let score = song_with(zones([short_zone()]));
    let bank = SampleBank::default();
    let loudest = |seconds: f64| {
        let mut pool = pool();
        pool.hit(&now(&score, &bank), LEAD, key(60), 1.0, 1, seconds);
        let heard = record(&mut pool, &score, &bank, ms(30.0), LEAD);
        heard.iter().map(|level| level.abs()).fold(0.0, f64::max)
    };
    let (brief, held) = (loudest(0.000_25), loudest(0.02));
    assert!(brief < 0.5 * held, "{brief} against {held}");
    // A length that is not a number holds it one frame, and is heard as briefly.
    assert!(loudest(f64::NAN) < brief);
}

#[test]
fn a_voice_that_runs_away_ends_and_is_silence_from_the_frame_it_ends_on() {
    // The zone lifts what its voice gives by 6 dB, and what goes round its loop is four
    // times as loud each frame, so it passes the most a frame holds in under seventy.
    let mut zone = runaway_zone(0.0, 0.0);
    zone.set_param(ZoneParam::Gain, 6.0).unwrap();
    let score = song_with(zones([zone]));
    let bank = SampleBank::default();
    let mut pool = pool();
    pool.play(&now(&score, &bank), &played(&score, LEAD, &tones(&[60])));
    let heard = record(&mut pool, &score, &bank, 4_096, LEAD);
    let ended = heard
        .iter()
        .rposition(|x| *x != 0.0)
        .map_or(0, |last| last + 1);
    assert!((40..70).contains(&ended), "{ended}");
    assert!(heard[ended - 1].abs() > 1e30, "{}", heard[ended - 1]);
    assert_eq!(pool.sounding(), 0);
}

#[test]
fn a_runaway_voice_through_a_resonant_instrument_filter_clears_immediately_in_pool_and_mixing() {
    // An instrument filter that is ringing at 1 kHz with resonance must not keep ringing
    // after its voice faults on a runaway loop: the rack and master are silent from the
    // fault frame onward, and a sibling voice on the same rack is left intact.
    let mut lead = zones([runaway_zone(0.0, 0.0)]);
    lead.set_param(
        InstrumentParam::Rack {
            param: RackParam::Cutoff,
        },
        1_000.0,
    )
    .unwrap();
    lead.set_param(
        InstrumentParam::Rack {
            param: RackParam::Resonance,
        },
        0.5,
    )
    .unwrap();
    let score = song_with(lead);
    let bank = SampleBank::default();
    let mut voices = pool();
    let mut mixing = Mixing::new(score.sound(), RATE);
    let mut block = super::Block::new();
    let mut master = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];

    voices.play(&now(&score, &bank), &played(&score, LEAD, &tones(&[60])));
    assert_eq!(voices.sounding(), 1);

    let lead_slot = slot(&score, LEAD);
    let mut retired_at_block = None;
    let mut fault_frame_global = None;
    let mut rack_heard = Vec::new();
    let mut master_heard = Vec::new();
    for blk_idx in 0..80 {
        let run = mixing.run();
        let n = run.frames().get();
        let at = Playhead::reading((blk_idx * AUDIO_SUB_BLOCK_FRAMES) as f64 / 6_000.0, BPM);
        assert_no_heap_operations(|| {
            voices.render(score.sound(), &bank, n, &mut block, None);
            mixing.render(&score, at, run, &block, &mut master);
        });
        let rack_slice = block.sound(lead_slot).unwrap_or(&[]);
        for i in 0..n {
            let f = rack_slice.get(i).copied().unwrap_or([0.0; 2]);
            assert!(f[0].is_finite() && f[1].is_finite(), "rack {blk_idx}:{i}");
            rack_heard.push(f);
        }
        for (i, &f) in master.iter().take(n).enumerate() {
            assert!(f[0].is_finite() && f[1].is_finite(), "master {blk_idx}:{i}");
            master_heard.push(f);
        }
        if retired_at_block.is_none() && voices.sounding() == 0 {
            retired_at_block = Some(blk_idx);
            // Every frame after the last non-zero frame in this block must be zero.
            let last_nz = rack_heard
                .iter()
                .rposition(|f| f[0] != 0.0 || f[1] != 0.0)
                .map_or(0, |idx| idx + 1);
            fault_frame_global = Some(last_nz);
        }
    }

    let retired_blk = retired_at_block.expect("runaway voice must retire");
    assert!(
        retired_blk <= 3,
        "voice should retire on the fault block, not ring on (retired at block {retired_blk})"
    );
    let fault_at = fault_frame_global.unwrap();
    let block_start = retired_blk * AUDIO_SUB_BLOCK_FRAMES;
    assert!((65..135).contains(&fault_at), "fault_at={fault_at}");
    assert!(
        fault_at > block_start,
        "fault_at={fault_at} must keep finite pre-fault frames after block start {block_start}"
    );
    assert!(
        rack_heard[block_start..fault_at]
            .iter()
            .any(|f| f[0] != 0.0 || f[1] != 0.0),
        "pre-fault finite frames of block {retired_blk} must be shaped into rack output"
    );
    for (i, (&r, &m)) in rack_heard[fault_at..]
        .iter()
        .zip(&master_heard[fault_at..])
        .enumerate()
    {
        assert_eq!(r, [0.0; 2], "rack non-zero {} frames after fault", i);
        assert_eq!(m, [0.0; 2], "master non-zero {} frames after fault", i);
    }

    // A sibling voice playing a steady tone on the same rack is undisturbed after its
    // runaway neighbour faults.
    let mut steady = short_zone();
    let mut runaway = runaway_zone(0.0, 0.0);
    steady.set_keys(KeyRange::only(60).unwrap());
    runaway.set_keys(KeyRange::only(62).unwrap());
    let mut pair = zones([steady, runaway]);
    pair.set_param(
        InstrumentParam::Rack {
            param: RackParam::Cutoff,
        },
        1_000.0,
    )
    .unwrap();
    pair.set_param(
        InstrumentParam::Rack {
            param: RackParam::Resonance,
        },
        0.5,
    )
    .unwrap();
    let pair_score = song_with(pair);
    let mut voices = pool();
    voices.play(
        &now(&pair_score, &bank),
        &played(&pair_score, LEAD, &tones(&[60, 62])),
    );
    assert_eq!(voices.sounding(), 2);
    let pair_heard = record(&mut voices, &pair_score, &bank, 512, LEAD);
    assert_eq!(voices.sounding(), 1);
    let tail_peak = pair_heard[256..]
        .iter()
        .map(|s| s.abs())
        .fold(0.0_f64, f64::max);
    assert!(
        tail_peak > 0.05 && tail_peak.is_finite(),
        "sibling voice must keep sounding cleanly: peak={tail_peak}"
    );
}

#[test]
fn a_sample_tried_out_plays_what_the_preview_holds_on_its_zones_root_until_another_is_held() {
    let score = song_with(zones([short_zone()]));
    let bank = SampleBank::default();
    let at = now(&score, &bank);
    // A sampler on a zone whose root is moved to C5, which takes the sampler's with
    // it, playing a 480 Hz tone at the rate the voices run at, looped.
    let params = SamplerParams {
        loop_mode: SampleLoopMode::Forward,
        ..SamplerParams::default()
    };
    let mut zone = build_zone(
        vec![
            module(1, "Sampler", sampler(None, params)),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    );
    zone.set_param(ZoneParam::RootMidi, 72.0).unwrap();
    let tone = synthetic_sample(48_000, 48_000, 480.0);
    let mut pool = pool();
    assert!(pool.hold_preview(Some(Arc::clone(&tone))).is_none());
    pool.audition_sample(&at, &zone, 1.0, 1);
    let mut block = super::Block::new();
    let mut heard = Vec::new();
    for _ in 0..75 {
        pool.render(score.sound(), &bank, 64, &mut block, None);
        let preview = block.previewed().unwrap_or(&[]);
        heard.extend(preview.iter().map(|frame| frame[0]));
    }
    // A tenth of a second of it goes through 48 cycles.
    let cycles = heard
        .windows(2)
        .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
        .count();
    assert!((47..=49).contains(&cycles), "{cycles}");

    // Holding another stops what read the one held, which is given back.
    let given_back = pool.hold_preview(Some(synthetic_sample(4_800, 48_000, 960.0)));
    assert!(given_back.is_some_and(|held| Arc::ptr_eq(&held, &tone)));
    assert!(!pool.is_auditioning());
    let mut last = 1.0_f32;
    for _ in 0..ms(50.0) / 64 {
        pool.render(score.sound(), &bank, 64, &mut block, None);
        let preview = block.previewed().unwrap_or(&[]);
        last = preview
            .iter()
            .fold(0.0, |most, frame| most.max(frame[0].abs()));
    }
    assert_eq!(last, 0.0);
}

#[test]
fn a_note_plays_every_zone_that_answers_but_a_silenced_one() {
    let mut silenced = short_zone();
    silenced.set_muted(true);
    let score = song_with(zones([short_zone(), short_zone(), silenced]));
    let bank = SampleBank::default();
    let at = now(&score, &bank);
    let mut pool = pool();
    pool.hit(&at, LEAD, key(60), 1.0, 1, HELD);
    assert_eq!(pool.sounding(), 2);

    // Something tried out plays the silenced zone too.
    let mut pool = self::pool();
    pool.audition(&at, LEAD, key(60), 1.0, 1, HELD);
    assert_eq!(pool.sounding(), 3);

    // A soloed zone plays though it is silenced, and nothing beside it does.
    let mut soloed = short_zone();
    soloed.set_muted(true);
    soloed.set_solo(true);
    let score = song_with(zones([short_zone(), soloed]));
    let mut pool = self::pool();
    pool.hit(&now(&score, &bank), LEAD, key(60), 1.0, 1, HELD);
    assert_eq!(pool.sounding(), 1);

    // Nor does anything beside a soloed zone that the key does not reach.
    let mut elsewhere = on_key(short_zone(), 100, None);
    elsewhere.set_solo(true);
    let score = song_with(zones([short_zone(), elsewhere]));
    let mut pool = self::pool();
    pool.hit(&now(&score, &bank), LEAD, key(60), 1.0, 1, HELD);
    assert_eq!(pool.sounding(), 0);
}

#[test]
fn a_zone_chokes_the_others_of_its_group_on_its_own_rack() {
    // The lead has the hats' group too, and rings as long as the open hat.
    let lead = Instrument::of(on_key(zone_gone_after(2_000.0), HAT_OPEN, Some(1)));
    let score = song_with(lead);
    let bank = SampleBank::default();
    let at = now(&score, &bank);

    let open_hat_and_lead = |pool: &mut Pool| {
        pool.hit(&at, KIT, key(HAT_OPEN), 1.0, 1, HELD);
        pool.hit(&at, LEAD, key(HAT_OPEN), 1.0, 2, HELD);
        listen(pool, &score, ms(50.0));
    };

    // Left alone, both ring on long after they were let go.
    let mut pool = pool();
    open_hat_and_lead(&mut pool);
    listen(&mut pool, &score, ms(600.0));
    assert_eq!(pool.sounding(), 2);

    // The kick is in no group and chokes nothing.
    pool.hit(&at, KIT, key(KICK), 1.0, 3, HELD);
    listen(&mut pool, &score, ms(600.0));
    assert_eq!(pool.sounding(), 2);

    // The shut hat cuts the open hat short, and leaves the lead.
    let mut pool = self::pool();
    open_hat_and_lead(&mut pool);
    pool.hit(&at, KIT, key(HAT_SHUT), 1.0, 3, HELD);
    listen(&mut pool, &score, ms(600.0));
    assert_eq!(pool.sounding(), 1);
    let left = listen(&mut pool, &score, ms(10.0));
    assert!(left.rack(&score, LEAD) > 0.0);
    assert_eq!(left.rack(&score, KIT), 0.0);
}

#[test]
fn with_every_voice_sounding_a_zone_takes_the_voice_it_chokes() {
    let score = song_with(Instrument::of(zone_gone_after(2_000.0)));
    let bank = SampleBank::default();
    let at = now(&score, &bank);
    // The lead's notes are older than the open hat, and with it every voice sounds.
    // What the lead plays next, after the shut hat or without it.
    let lead_after = |shut: bool| {
        let mut pool = pool();
        for seed in 0..VOICES - 1 {
            pool.hit(&at, LEAD, key(60), 1.0, seed as u32, HELD);
        }
        listen(&mut pool, &score, 64);
        pool.hit(&at, KIT, key(HAT_OPEN), 1.0, 1, HELD);
        listen(&mut pool, &score, 64);
        assert_eq!(pool.sounding(), VOICES);
        if shut {
            pool.hit(&at, KIT, key(HAT_SHUT), 1.0, 2, HELD);
        }
        record(&mut pool, &score, &bank, ms(20.0), LEAD)
    };
    assert!(lead_after(true) == lead_after(false));
}

#[test]
fn zones_struck_together_do_not_choke_each_other() {
    let both = [
        on_key(zone_gone_after(2_000.0), HAT_OPEN, Some(1)),
        on_key(zone_gone_after(2_000.0), HAT_OPEN, Some(1)),
    ];
    let score = song_with(zones(both));
    let bank = SampleBank::default();
    let mut pool = pool();
    pool.hit(&now(&score, &bank), LEAD, key(HAT_OPEN), 1.0, 1, HELD);
    listen(&mut pool, &score, ms(600.0));
    assert_eq!(pool.sounding(), 2);

    // The next note chokes both, and its own two ring.
    pool.hit(&now(&score, &bank), LEAD, key(HAT_OPEN), 1.0, 2, HELD);
    assert_eq!(pool.sounding(), 4);
    listen(&mut pool, &score, ms(600.0));
    assert_eq!(pool.sounding(), 2);
}

#[test]
fn a_zone_played_one_note_at_a_time_keeps_one_voice() {
    let bank = SampleBank::default();
    let many = song_with(Instrument::of(short_zone()));
    let mut pool = pool();
    pool.hit(&now(&many, &bank), LEAD, key(60), 1.0, 1, HELD);
    pool.hit(&now(&many, &bank), LEAD, key(64), 1.0, 2, HELD);
    assert_eq!(pool.sounding(), 2);

    for legato in [false, true] {
        let one = song_with(Instrument::of(mono(short_zone(), legato)));
        let mut pool = self::pool();
        pool.hit(&now(&one, &bank), LEAD, key(60), 1.0, 1, HELD);
        listen(&mut pool, &one, ms(20.0));
        pool.hit(&now(&one, &bank), LEAD, key(64), 1.0, 2, HELD);
        assert_eq!(pool.sounding(), 1);
        // The note that took over is heard from the first frame, where a voice from
        // rest would only be starting to speak.
        let taken_over = listen(&mut pool, &one, 8);
        assert!(taken_over.rack(&one, LEAD) > 0.01);
    }
}

#[test]
fn a_key_holds_its_note_until_it_comes_up() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let mut pool = pool();
    pool.key_down(&at, LEAD, key(60), 1.0, 1);
    listen(&mut pool, &score, ms(2_000.0));
    assert_eq!(pool.sounding(), 1);

    let mut serial = 10;
    pool.key_up(&at, LEAD, key(61), &mut serial);
    listen(&mut pool, &score, ms(100.0));
    assert_eq!(pool.sounding(), 1);

    pool.key_up(&at, LEAD, key(60), &mut serial);
    listen(&mut pool, &score, ms(100.0));
    assert_eq!(pool.sounding(), 0);
    assert_eq!(serial, 10);
}

#[test]
fn a_key_struck_again_lets_go_of_the_note_it_held() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let mut pool = pool();
    pool.key_down(&at, LEAD, key(60), 1.0, 1);
    listen(&mut pool, &score, ms(50.0));
    pool.key_down(&at, LEAD, key(60), 1.0, 2);
    assert_eq!(pool.sounding(), 2);
    listen(&mut pool, &score, ms(100.0));
    assert_eq!(pool.sounding(), 1);
}

#[test]
fn a_zone_played_one_note_at_a_time_falls_back_to_the_last_key_still_held() {
    let score = song_with(Instrument::of(mono(short_zone(), true)));
    let bank = SampleBank::default();
    let at = now(&score, &bank);
    let mut pool = pool();
    let mut serial = 0;
    pool.key_down(&at, LEAD, key(60), 1.0, 1);
    pool.key_down(&at, LEAD, key(64), 1.0, 2);
    pool.key_down(&at, LEAD, key(67), 1.0, 3);
    assert_eq!(pool.sounding(), 1);

    // Each key that comes up hands the voice to the last still down.
    for up in [67, 64] {
        pool.key_up(&at, LEAD, key(up), &mut serial);
        listen(&mut pool, &score, ms(200.0));
        assert_eq!(pool.sounding(), 1);
    }
    assert_eq!(serial, 2);
    pool.key_up(&at, LEAD, key(60), &mut serial);
    listen(&mut pool, &score, ms(200.0));
    assert_eq!((pool.sounding(), serial), (0, 2));
}

#[test]
fn cleared_the_keys_that_were_down_are_handed_no_note() {
    let score = song_with(Instrument::of(mono(short_zone(), true)));
    let bank = SampleBank::default();
    let at = now(&score, &bank);
    let mut pool = pool();
    let mut serial = 0;
    pool.key_down(&at, LEAD, key(60), 1.0, 1);
    pool.key_down(&at, LEAD, key(64), 1.0, 2);
    pool.clear();
    assert_eq!(pool.sounding(), 0);

    // A key struck and let go afterwards is the only one down: its note ends.
    pool.key_down(&at, LEAD, key(67), 1.0, 3);
    pool.key_up(&at, LEAD, key(67), &mut serial);
    listen(&mut pool, &score, ms(200.0));
    assert_eq!((pool.sounding(), serial), (0, 0));
}

#[test]
fn every_key_is_let_go_at_once() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let mut pool = pool();
    for note in [60, 64, 67] {
        pool.key_down(&at, LEAD, key(note), 1.0, 1);
    }
    pool.key_down(&at, KIT, key(KICK), 1.0, 1);
    // A note of the score is not a key's to let go.
    pool.play(&at, &played(&score, LEAD, &tones(&[72])));
    assert_eq!(pool.sounding(), 5);
    pool.release_keys();
    listen(&mut pool, &score, ms(60.0));
    assert_eq!(pool.sounding(), 1);
}

#[test]
fn what_is_tried_out_on_a_silenced_rack_is_heard_on_the_preview_and_seen_on_the_rack() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let mut pool = pool();
    pool.audition(&at, LEAD, key(60), 1.0, 1, HELD);
    assert!(pool.is_auditioning());
    let silenced = song(sound_under(racks(), muted(LEAD), 4)).finish();
    let silenced = silenced.expect("a score");
    let heard = listen(&mut pool, &silenced, ms(20.0));
    assert_eq!(heard.rack(&score, LEAD), 0.0);
    assert!(heard.preview > 0.01 && heard.scope(&score, LEAD) > 0.01);

    // On a rack that is heard it sounds through the rack.
    let heard = listen(&mut pool, &score, ms(20.0));
    assert!(heard.rack(&score, LEAD) > 0.01);
    assert_eq!(heard.preview, 0.0);

    // A note of the score on the silenced rack is not the preview's.
    let mut pool = self::pool();
    pool.play(&at, &played(&score, LEAD, &tones(&[60])));
    let heard = listen(&mut pool, &silenced, ms(20.0));
    assert!(heard.rack(&score, LEAD) > 0.01);
    assert_eq!(heard.preview, 0.0);
    assert!(!pool.is_auditioning());
}

#[test]
fn what_is_tried_out_on_a_silenced_rack_fades_on_the_preview_when_its_voice_is_taken() {
    let lead = Instrument::of(zone_gone_after(2_000.0));
    let silenced = song(sound_under(racks_with(lead), muted(LEAD), 4));
    let (silenced, bank) = (silenced.finish().unwrap(), SampleBank::default());
    let at = now(&silenced, &bank);
    let mut pool = pool();
    pool.audition(&at, LEAD, key(60), 1.0, 1, HELD);
    let sounding = lead_and_preview(&mut pool, &silenced, ms(20.0));
    let [_, last] = sounding[sounding.len() - 1];
    assert!(last[0].abs() > 1e-3, "{last:?}");

    // The kit asks for every voice, and takes the one trying the lead out last.
    for seed in 0..VOICES as u32 {
        pool.hit(&at, KIT, key(KICK), 1.0, seed, HELD);
    }
    assert!(!pool.is_auditioning());
    let taken = lead_and_preview(&mut pool, &silenced, ms(5.0));
    assert_eq!(taken[0][1], last);
    assert!(taken.iter().all(|[lead, _]| *lead == [0.0; 2]));
}

#[test]
fn trying_something_out_stops_what_was_being_tried() {
    let score = song_with(Instrument::of(zone_gone_after(2_000.0)));
    let bank = SampleBank::default();
    let at = now(&score, &bank);
    let mut pool = pool();
    pool.audition(&at, LEAD, key(60), 1.0, 1, HELD);
    pool.hit(&at, LEAD, key(72), 1.0, 2, HELD);
    pool.audition(&at, LEAD, key(64), 1.0, 3, HELD);
    assert_eq!(pool.sounding(), 3);

    // Told to stop, it rings out and is no longer being tried; what a hand played
    // is left alone.
    pool.stop_auditions();
    assert!(!pool.is_auditioning());
    assert_eq!(pool.sounding(), 3);
}

#[test]
fn something_tried_out_is_held_as_long_as_asked_and_is_being_tried_until_its_tail_is_over() {
    // The lead takes 700 ms to open and 300 ms to go.
    let mut slow = default_synth_zone();
    adjust(&mut slow, 4, |kind| {
        if let ModuleKind::Env(amp) = kind {
            amp.attack_ms = 700.0;
            amp.decay_ms = 50.0;
            amp.sustain = 0.85;
            amp.release_ms = 300.0;
        }
    });
    let score = song_with(Instrument::of(slow));
    let bank = SampleBank::default();
    let mut pool = pool();
    // Held for a second.
    pool.audition(&now(&score, &bank), LEAD, key(60), 0.9, 1, 1.0);
    let loudest_of_next =
        |pool: &mut Pool, milliseconds| listen(pool, &score, ms(milliseconds)).rack(&score, LEAD);

    // A quarter of a second in it is still opening; at eight tenths it is open.
    let opening = loudest_of_next(&mut pool, 250.0);
    loudest_of_next(&mut pool, 500.0);
    let open = loudest_of_next(&mut pool, 100.0);
    assert!(open > opening * 1.5 && open > 0.05, "{opening} then {open}");
    assert!(pool.is_auditioning());

    // Let go at a second, it is still heard, and still being tried, as it goes.
    loudest_of_next(&mut pool, 250.0);
    let going = loudest_of_next(&mut pool, 50.0);
    assert!(going > 0.01 && going < open, "{going} after {open}");
    assert!(pool.is_auditioning());

    // Its tail over, nothing is being tried.
    loudest_of_next(&mut pool, 2_500.0);
    assert!(!pool.is_auditioning());
    assert_eq!(pool.sounding(), 0);
}

#[test]
fn notes_struck_by_hand_sound_together_beside_what_is_tried_out_and_are_not_it() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let mut pool = pool();
    let chord = |pool: &mut Pool, seed: u32| {
        for (nth, note) in [60, 64, 67].into_iter().enumerate() {
            pool.hit(&at, LEAD, key(note), 1.0, seed + nth as u32, HELD);
        }
    };
    chord(&mut pool, 1);
    assert_eq!(pool.sounding(), 3);
    assert!(!pool.is_auditioning());

    // Struck while something is tried out, they leave it sounding and being tried.
    pool.audition(&at, LEAD, key(48), 1.0, 9, HELD);
    chord(&mut pool, 10);
    assert_eq!(pool.sounding(), 7);
    assert!(pool.is_auditioning());
}

#[test]
fn what_is_not_in_the_song_is_tried_out_on_the_preview_alone() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let mut pool = pool();
    pool.audition_instrument(&at, &kit(), key(KICK), 0.9, 1, HELD);
    assert!(pool.is_auditioning());
    assert_eq!(pool.sounding(), 1);
    let heard = listen(&mut pool, &score, ms(20.0));
    assert!(heard.preview > 0.01);
    for rack in [LEAD, ROOM, KIT] {
        assert_eq!(
            (heard.rack(&score, rack), heard.scope(&score, rack)),
            (0.0, 0.0)
        );
    }

    // A key no zone answers to plays the first zone at its own root.
    pool.audition_instrument(&at, &kit(), key(100), 0.9, 2, HELD);
    assert_eq!(pool.sounding(), 1);
    assert!(listen(&mut pool, &score, ms(20.0)).preview > 0.01);

    // A zone by itself, and it stops when told to, fading out within a few tens of
    // milliseconds.
    pool.audition_sample(&at, &default_synth_zone(), 1.0, 3);
    assert_eq!(pool.sounding(), 1);
    assert!(listen(&mut pool, &score, ms(20.0)).preview > 0.01);
    pool.stop_auditions();
    assert_eq!(pool.sounding(), 0);
    assert!(listen(&mut pool, &score, ms(30.0)).preview > 0.0);
    assert_eq!(listen(&mut pool, &score, ms(20.0)).preview, 0.0);
}

/// Renders so many frames of the pool's voices, and gives everything the lead and the
/// preview played, frame by frame.
fn lead_and_preview(pool: &mut Pool, score: &Score, frames: usize) -> Vec<[[f32; 2]; 2]> {
    let bank = SampleBank::default();
    let mut block = super::Block::new();
    let mut heard = Vec::with_capacity(frames);
    while heard.len() < frames {
        let run = (frames - heard.len()).min(64);
        pool.render(score.sound(), &bank, run, &mut block, None);
        let lead = block.sound(slot(score, LEAD));
        let previewed = block.previewed();
        for at in 0..run {
            let of = |sound: Option<&[[f32; 2]]>| sound.and_then(|s| s.get(at).copied());
            heard.push([
                of(lead).unwrap_or_default(),
                of(previewed).unwrap_or_default(),
            ]);
        }
    }
    heard
}

/// The largest step from one frame to the next of one side of a sound.
fn largest_step(heard: &[f64]) -> f64 {
    let steps = heard.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    steps.fold(0.0, f64::max)
}

/// How much of a frame a voice let go at once still gives ten milliseconds later.
const TEN_MS_ON: f64 = 1e-3;

#[test]
fn what_is_tried_out_apart_from_the_song_fades_from_its_last_frame_when_it_is_stopped() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let ringing = Instrument::of(zone_gone_after(300.0));
    let mut pool = pool();
    pool.audition_instrument(&now(&score, &bank), &ringing, key(60), 1.0, 1, HELD);
    let sounding = lead_and_preview(&mut pool, &score, ms(40.0));
    let [_, last] = sounding[sounding.len() - 1];
    assert!(last[0].abs() > 1e-3, "{last:?}");

    pool.stop_auditions();
    let stopped = lead_and_preview(&mut pool, &score, ms(40.0));
    let fading: Vec<f64> = stopped
        .iter()
        .map(|[_, tried]| f64::from(tried[0]))
        .collect();
    // Its first frame is the last it gave, and from there it goes down ever more
    // slowly, as a voice let go at once does: 60 dB in ten milliseconds, and then
    // nothing at all once it is below the floor of silence.
    assert_eq!(stopped[0][1], last);
    let steps: Vec<f64> = fading
        .windows(2)
        .map(|two| (two[1] - two[0]).abs())
        .collect();
    let gone = fading.iter().position(|&level| level == 0.0).unwrap();
    assert!(steps[..gone - 1].windows(2).all(|two| two[1] < two[0]));
    let down = fading[ms(10.0)] / fading[0];
    assert!((down - TEN_MS_ON).abs() < 1e-5, "{down}");
    assert!(fading[gone - 1].abs() < 1e-6, "{}", fading[gone - 1]);
    assert!(fading[gone..].iter().all(|&level| level == 0.0));
}

/// A zone that loops a sample of one level, 0.8 on the left and 0.2 on the right, for
/// as long as its note lasts; and the sample.
fn level_held() -> (Zone, SampleBank) {
    let looping = SamplerParams {
        root_midi: 60,
        sample_end: 512,
        loop_mode: SampleLoopMode::Forward,
        loop_end: 512,
        one_shot: false,
        ..SamplerParams::default()
    };
    let zone = build_zone(
        vec![
            module(1, "Smp", sampler(Some("./level.wav"), looping)),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    );
    let key = ModuleSampleKey {
        rack: LEAD,
        zone: FIRST,
        module: id!(ModuleId(1)),
    };
    let level = sample(
        RATE as u32,
        vec![0.8; 512].into(),
        Some(vec![0.2; 512].into()),
    );
    (zone, SampleBank::from([(key, level)]))
}

#[test]
fn every_voice_taken_while_it_sounds_fades_on_its_own_however_many_are_taken_and_whenever() {
    let (zone, bank) = level_held();
    let score = song_with(Instrument::of(zone));
    let at = now(&score, &bank);
    let note = tones(&[60]);
    let (opening, after) = (ms(4.0), ms(36.0));
    // What the lead plays from a pool with every voice sounding the same note of it,
    // once the note has opened, while hits on the kit take so many of its voices at
    // once, so many frames on.
    let heard = |taking: &[(usize, u32)]| {
        let mut pool = pool();
        for _ in 0..VOICES {
            pool.play(&at, &played(&score, LEAD, &note));
        }
        record(&mut pool, &score, &bank, opening, LEAD);
        let mut heard = Vec::new();
        for &(on, voices) in taking {
            heard.extend(record(&mut pool, &score, &bank, on - heard.len(), LEAD));
            for seed in 0..voices {
                pool.hit(&at, KIT, key(KICK), 1.0, seed, HELD);
            }
        }
        let left = after - heard.len();
        heard.extend(record(&mut pool, &score, &bank, left, LEAD));
        heard
    };
    let whole = heard(&[]);
    let level = whole[0];
    assert!(
        whole.iter().all(|&heard| heard == level) && level > 100.0,
        "{level}"
    );
    // What goes from the lead when voices are taken.
    let missing = |taking: &[(usize, u32)]| -> Vec<f64> {
        let taken = heard(taking);
        whole
            .iter()
            .zip(taken)
            .map(|(whole, taken)| whole - taken)
            .collect()
    };
    let near = |missing: f64, expected: f64| (missing - expected).abs() < 1e-5 * level;

    // What 48 voices taken at once played goes from the lead as it would if they were
    // let go at once: none of it on the first frame, all but a thousandth ten
    // milliseconds on, and all of it once their fade is over.
    let taken_away = level * 48.0 / VOICES as f64;
    let at_once = missing(&[(0, 48)]);
    assert!(near(at_once[0], 0.0), "{}", at_once[0]);
    let at_ten = at_once[ms(10.0)];
    assert!(near(at_ten, taken_away * (1.0 - TEN_MS_ON)), "{at_ten}");
    assert!(at_once[ms(32.0)..]
        .iter()
        .all(|&gone| near(gone, taken_away)));

    // Voices taken a millisecond after others, or when the others have all but
    // faded, each go as they would were they the only ones taken.
    let first = missing(&[(0, 24)]);
    for later in [ms(1.0), ms(20.0)] {
        let then = missing(&[(later, 24)]);
        let both = missing(&[(0, 24), (later, 24)]);
        let apart = (0..after).find(|&at| !near(both[at], first[at] + then[at]));
        assert_eq!(apart, None, "taken {later} frames later");
    }
}

#[test]
fn a_note_that_takes_over_a_sounding_voice_carries_on_through_its_instruments_filter() {
    // A zone played one note at a time, not legato, that holds its level, under an
    // instrument whose filter is closed far down.
    let mut zone = mono(zone_gone_after(200.0), false);
    adjust(&mut zone, 4, |kind| {
        if let ModuleKind::Env(amp) = kind {
            amp.attack_ms = 0.5;
            amp.decay_ms = 1.0;
            amp.sustain = 1.0;
        }
    });
    let mut lead = Instrument::of(zone);
    let cutoff = InstrumentParam::Rack {
        param: RackParam::Cutoff,
    };
    lead.set_param(cutoff, 600.0).unwrap();
    let score = song_with(lead);
    let bank = SampleBank::default();
    let mut pool = pool();
    pool.key_down(&now(&score, &bank), LEAD, key(48), 1.0, 1);
    let before = record(&mut pool, &score, &bank, 2_560, LEAD);

    // The same key again: nothing the voice makes need move.
    pool.key_down(&now(&score, &bank), LEAD, key(48), 1.0, 2);
    assert_eq!(pool.sounding(), 1);
    let after = record(&mut pool, &score, &bank, 64, LEAD);

    let steady = largest_step(&before[before.len() - 600..]);
    let around = [before[before.len() - 1], after[0], after[1], after[2]];
    let across = largest_step(&around);
    assert!(
        steady > 0.0 && across <= steady * 1.5,
        "{across} across, against {steady}"
    );
}

#[test]
fn a_zone_played_one_note_at_a_time_in_a_choke_group_carries_its_own_voice_on_legato() {
    let bank = SampleBank::default();
    let held_then_taken_over = |group: Option<u8>| {
        // Open at once, then down to a fifth: a note that starts again rises, and one
        // that carries on stays where it is.
        let mut zone = mono(zone_gone_after(200.0), true);
        let group = group.map(|number| ChokeGroup::new(number).unwrap());
        zone.set_choke_group(group);
        adjust(&mut zone, 4, |kind| {
            if let ModuleKind::Env(amp) = kind {
                amp.attack_ms = 1.0;
                amp.decay_ms = 60.0;
                amp.sustain = 0.2;
            }
        });
        let score = song_with(Instrument::of(zone));
        let mut pool = pool();
        pool.key_down(&now(&score, &bank), LEAD, key(60), 1.0, 1);
        listen(&mut pool, &score, ms(500.0));
        let held = listen(&mut pool, &score, ms(20.0)).rack(&score, LEAD);
        pool.key_down(&now(&score, &bank), LEAD, key(64), 1.0, 2);
        let taken_over = listen(&mut pool, &score, ms(20.0)).rack(&score, LEAD);
        assert_eq!(pool.sounding(), 1);
        (held, taken_over)
    };

    let (held, free) = held_then_taken_over(None);
    assert!(
        held > 0.01 && (free / held - 1.0).abs() < 0.2,
        "{free} after {held}"
    );
    let (held, grouped) = held_then_taken_over(Some(1));
    assert!((grouped / held - 1.0).abs() < 0.2, "{grouped} after {held}");
}

#[test]
fn every_way_of_playing_by_hand_takes_a_velocity_past_its_range_as_the_end_it_is_past() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let apart = Instrument::of(short_zone());
    let alone = default_synth_zone();
    type Way<'a> = &'a dyn Fn(&mut Pool, f32);
    let ways: [(&str, Way<'_>); 5] = [
        ("a hit", &|pool, velocity| {
            pool.hit(&at, LEAD, key(72), velocity, 1, HELD)
        }),
        ("a key", &|pool, velocity| {
            pool.key_down(&at, LEAD, key(72), velocity, 1);
        }),
        ("a rack tried out", &|pool, velocity| {
            pool.audition(&at, LEAD, key(72), velocity, 1, HELD);
        }),
        ("an instrument tried out", &|pool, velocity| {
            pool.audition_instrument(&at, &apart, key(72), velocity, 1, HELD);
        }),
        ("a zone tried out", &|pool, velocity| {
            pool.audition_sample(&at, &alone, velocity, 1);
        }),
    ];
    let heard = |way: Way<'_>, velocity: f32| {
        let mut pool = pool();
        way(&mut pool, velocity);
        lead_and_preview(&mut pool, &score, ms(30.0))
    };
    for (way, play) in ways {
        let full = heard(play, 1.0);
        assert!(full.iter().any(|frame| frame != &[[0.0; 2]; 2]), "{way}");
        assert!(heard(play, 3.0) == full, "{way}");
        let silent = heard(play, 0.0);
        for velocity in [-1.0, f32::NAN] {
            assert!(heard(play, velocity) == silent, "{way} at {velocity}");
        }
    }
}

/// A zone whose filter and drive feed back into one another past a closed amplifier,
/// ringing on after its note has ended for as long as the feedback holds it.
fn ringing_on(feedback: f32) -> Zone {
    use cadence_dsp::filter::FilterMode;
    use cadence_dsp::saturate::DriveMode;
    use cadence_sound::instrument::{DriveModule, EnvModule, FilterModule};
    let tone = ModuleKind::Vco(VcoModule {
        waveform: Waveform::Sine,
        level: 0.8,
        ..VcoModule::default()
    });
    let shape = EnvModule {
        attack_ms: 1.0,
        decay_ms: 10.0,
        sustain: 0.5,
        release_ms: 10.0,
        ..EnvModule::default()
    };
    let filter = FilterModule {
        mode: FilterMode::BandPass,
        cutoff_hz: 440.0,
        resonance: 0.85,
        ..FilterModule::default()
    };
    let drive = DriveModule {
        mode: DriveMode::Tape,
        drive: 0.65,
        output_db: 6.0,
        ..DriveModule::default()
    };
    build_zone(
        vec![
            module(1, "Tone", tone),
            module(2, "Shape", ModuleKind::Env(shape)),
            module(3, "Amp", ModuleKind::Vca(VcaModule::default())),
            module(4, "Filter", ModuleKind::Filter(filter)),
            module(5, "Drive", ModuleKind::Drive(drive)),
            module(6, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 3, InPort::In, 1.0),
            cable(2, 2, 3, InPort::Cv, 1.0),
            cable(3, 3, 4, InPort::In, 1.0),
            cable(4, 4, 5, InPort::In, 1.0),
            cable(5, 5, 4, InPort::In, feedback),
            cable(6, 5, 6, InPort::In, 1.0),
        ],
    )
}

/// The loudest a stretch of sound is.
fn peak(heard: &[f64]) -> f64 {
    heard.iter().map(|level| level.abs()).fold(0.0, f64::max)
}

#[test]
fn a_voice_that_rings_on_sounds_as_long_as_it_rings_and_ends_once_it_is_quiet() {
    let score = song_with(Instrument::of(ringing_on(1.5)));
    let bank = SampleBank::default();
    let mut pool = pool();
    pool.hit(&now(&score, &bank), LEAD, key(60), 1.0, 1, HELD);
    let rang = record(&mut pool, &score, &bank, ms(5_000.0), LEAD);
    assert_eq!(pool.sounding(), 1);

    // Seconds after its note it rings as loudly as it did one second in.
    let early = &rang[ms(1_000.0)..ms(1_100.0)];
    let (steady, loud) = (largest_step(early), peak(early));
    let late = peak(&rang[ms(4_900.0)..]);
    assert!(
        loud > 1e-2 && (late / loud - 1.0).abs() < 1e-2,
        "{late} late, against {loud}"
    );

    // What keeps it ringing is taken away: it dies away by itself, and the voice ends
    // once it is quiet, with no step larger than the tone itself makes.
    let quiet = song_with(Instrument::of(ringing_on(0.0)));
    pool.rewritten(quiet.sound());
    pool.follow(&quiet, 0.0, BPM);
    let dying = record(&mut pool, &quiet, &bank, ms(500.0), LEAD);
    assert_eq!(pool.sounding(), 0);
    let ended = dying.iter().rposition(|&level| level != 0.0).unwrap_or(0);
    let last = dying.get(ended).map_or(0.0, |level| level.abs());
    let going = largest_step(&[&rang[rang.len() - 1..], &dying[..]].concat());
    assert!(
        last < loud * 1e-3 && going <= steady * 1.5,
        "{last} last and {going} going, against {loud} and {steady}"
    );
}

#[test]
fn a_lock_sets_a_note_apart_and_holds_what_it_set() {
    let (score, bank) = (song_that_fades(), SampleBank::default());
    let at = now(&score, &bank);
    let chord = tones(&[60]);
    let loud = |pool: &mut Pool| listen(pool, &score, ms(40.0)).rack(&score, LEAD);

    let mut free = pool();
    free.play(&at, &played(&score, LEAD, &chord));
    let at_rest = loud(&mut free);

    let locks = [lock(RackParam::Gain, -12.0)];
    let mut held = pool();
    held.play(
        &at,
        &Played {
            locks: &locks,
            ..played(&score, LEAD, &chord)
        },
    );
    let locked = loud(&mut held);
    let quarter = cadence_dsp::level::db_to_lin(-12.0);
    assert!(
        (locked / at_rest - quarter).abs() < 0.01,
        "{locked} / {at_rest}"
    );

    // The transport reaches where the lane has the level low: the free note follows
    // it down and the locked note stays.
    free.follow(&score, 2.0, BPM);
    held.follow(&score, 2.0, BPM);
    listen(&mut free, &score, ms(20.0));
    listen(&mut held, &score, ms(20.0));
    let (followed, stayed) = (loud(&mut free), loud(&mut held));
    assert!(followed < locked * 0.5, "{followed} against {locked}");
    assert!(stayed > locked * 0.5, "{stayed} against {locked}");
}

#[test]
fn a_lock_on_what_its_zone_no_longer_has_is_passed_over() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let chord = tones(&[60]);
    let loud = |pool: &mut Pool| listen(pool, &score, ms(40.0)).rack(&score, LEAD);
    let mut plain = pool();
    plain.play(&at, &played(&score, LEAD, &chord));

    // A note that waited to start may name a module, a cable or a zone that has since
    // been taken out. Its other locks still set it apart.
    let gone = id!(ModuleId(99));
    let module = InstrumentParam::Module {
        zone: FIRST,
        module: gone,
        param: ModuleParam::Level,
    };
    let cable = InstrumentParam::Cable {
        zone: FIRST,
        cable: id!(CableId(99)),
    };
    let zone = InstrumentParam::Zone {
        zone: id!(ZoneId(99)),
        param: ZoneParam::Gain,
    };
    let marker = MarkerRef {
        zone: FIRST,
        module: gone,
        marker: SampleMarker::Start,
    };
    let locks = [
        Lock::new(module.into(), 1.0),
        Lock::new(cable.into(), 1.0),
        Lock::new(zone.into(), 0.0),
        Lock::new(Control::Marker(marker), 0.5),
        lock(RackParam::Gain, -12.0),
    ];
    let mut locked = pool();
    locked.play(
        &at,
        &Played {
            locks: &locks,
            ..played(&score, LEAD, &chord)
        },
    );
    assert_eq!(locked.sounding(), 1);
    let quarter = cadence_dsp::level::db_to_lin(-12.0);
    let (plain, locked) = (loud(&mut plain), loud(&mut locked));
    assert!(
        (locked / plain - quarter).abs() < 0.01,
        "{locked} / {plain}"
    );
}

#[test]
fn locks_on_a_samplers_edges_play_another_stretch_of_its_sample_for_one_note() {
    // A sampler that plays frames 120 to 1120 of its sample once through. The stretch
    // from 2371 to 3371 of the sample is a quarter as loud as the rest.
    let playing = SamplerParams {
        root_midi: 60,
        sample_start: 120,
        sample_end: 1_120,
        one_shot: true,
        ..SamplerParams::default()
    };
    let zone = build_zone(
        vec![
            module(1, "Smp", sampler(Some("./hit.wav"), playing)),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    );
    let score = song_with(Instrument::of(zone));
    let mut left: Vec<f32> = (0..4_800)
        .map(|n| (std::f64::consts::TAU * 440.0 * f64::from(n) / RATE).sin() as f32)
        .collect();
    for quiet in &mut left[2_371..3_371] {
        *quiet *= 0.25;
    }
    let key = ModuleSampleKey {
        rack: LEAD,
        zone: FIRST,
        module: id!(ModuleId(1)),
    };
    let bank = SampleBank::from([(key, sample(RATE as u32, left.into(), None))]);

    // Places along the sample's 4800 frames: 2400 to 3300.
    let edge = |marker, position| {
        let marker = MarkerRef {
            zone: FIRST,
            module: id!(ModuleId(1)),
            marker,
        };
        Lock::new(Control::Marker(marker), position)
    };
    let locks = [
        edge(SampleMarker::End, 3_300.0 / 4_800.0),
        edge(SampleMarker::Start, 2_400.0 / 4_800.0),
    ];
    let chord = tones(&[60]);
    let mut pool = pool();
    let mut block = super::Block::new();
    let mut peaks = [0.0_f32; 3];
    assert_no_heap_operations(|| {
        for (hit, peak) in peaks.iter_mut().enumerate() {
            let held: &[Lock] = if hit == 1 { &locks } else { &[] };
            let note = Played {
                locks: held,
                ..played(&score, LEAD, &chord)
            };
            pool.play(&now(&score, &bank), &note);
            for _ in 0..40 {
                pool.render(score.sound(), &bank, 64, &mut block, None);
                let sound = block.sound(slot(&score, LEAD)).unwrap_or(&[]);
                *peak = sound
                    .iter()
                    .fold(*peak, |peak, frame| peak.max(frame[0].abs()));
            }
        }
    });
    assert!(peaks[0] > 0.5, "{peaks:?}");
    assert!((peaks[1] / peaks[0] - 0.25).abs() < 0.03, "{peaks:?}");
    assert!((peaks[2] - peaks[0]).abs() < 0.01, "{peaks:?}");
    // Each voice ends with its note.
    listen(&mut pool, &score, ms(100.0));
    assert_eq!(pool.sounding(), 0);
}

#[test]
fn a_zones_place_and_level_and_its_instruments_tuning_reach_its_rack() {
    // Two layers on every key: one hard left, one hard right and 6 dB up.
    let layer = |pan: f32, gain_db: f32| {
        let mut zone = short_zone();
        zone.set_param(ZoneParam::Pan, pan).unwrap();
        zone.set_param(ZoneParam::Gain, gain_db).unwrap();
        zone
    };
    let score = song_with(zones([layer(-1.0, 0.0), layer(1.0, 6.0)]));
    let bank = SampleBank::default();
    let mut pool = pool();
    pool.play(&now(&score, &bank), &played(&score, LEAD, &tones(&[60])));
    assert_eq!(pool.sounding(), 2);
    let [left, right] = listen(&mut pool, &score, ms(40.0)).sides(&score, LEAD);
    let doubled = cadence_dsp::level::db_to_lin(6.0);
    assert!(left > 0.05);
    assert!((right / left - doubled).abs() < 0.05, "{right} / {left}");

    // A note locked hard to the right of a zone in the centre is heard there alone.
    let centred = empty_song();
    let to_the_right = InstrumentParam::Zone {
        zone: FIRST,
        param: ZoneParam::Pan,
    };
    let locks = [Lock::new(to_the_right.into(), 1.0)];
    let chord = tones(&[60]);
    let mut pool = self::pool();
    pool.play(
        &now(&centred, &bank),
        &Played {
            locks: &locks,
            ..played(&centred, LEAD, &chord)
        },
    );
    let [left, right] = listen(&mut pool, &centred, ms(40.0)).sides(&centred, LEAD);
    assert!(right > 0.05 && left < right * 0.001, "{left} and {right}");

    // The A above middle C, as written and with its instrument tuned an octave up.
    let power_at_a = |tune: f32| {
        let mut lead = Instrument::of(short_zone());
        let tuning = InstrumentParam::Rack {
            param: RackParam::Tune,
        };
        lead.set_param(tuning, tune).unwrap();
        let score = song_with(lead);
        let mut pool = self::pool();
        pool.key_down(&now(&score, &bank), LEAD, key(69), 1.0, 1);
        let heard = record(&mut pool, &score, &bank, 4_800, LEAD);
        dft_power(&heard[960..], 440.0, RATE)
    };
    let (written, tuned) = (power_at_a(0.0), power_at_a(12.0));
    assert!(
        written > 0.0 && tuned < written * 0.01,
        "{tuned} against {written}"
    );
}

/// How much of a signal is in its top: the power of its frame-to-frame change
/// against its own.
fn brightness(signal: &[f64]) -> f64 {
    let change: f64 = signal
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).powi(2))
        .sum();
    let power: f64 = signal.iter().map(|sample| sample * sample).sum();
    change / power
}

#[test]
fn a_lock_on_a_module_or_a_cable_holds_against_the_lanes_and_what_is_free_follows_them() {
    let bank = SampleBank::default();
    let lead = Instrument::of(short_zone());
    let place = |target: InstrumentParam, value: f32| lead.spec(target).unwrap().normalize(value);
    let over_the_song = |target: InstrumentParam, values: [f32; 4]| {
        let mut sound = sound(racks(), 4);
        let moving = Moving::new(ValueMode::Hold, values.map(|value| place(target, value)));
        sound.drive(LEAD, target, moving.unwrap()).unwrap();
        song(sound).finish().unwrap()
    };
    let chord = tones(&[60]);
    let start = |score: &Score, locks: &[Lock]| {
        let mut pool = pool();
        let note = Played {
            locks,
            ..played(score, LEAD, &chord)
        };
        pool.play(&now(score, &bank), &note);
        pool
    };

    // The filter's cutoff: a lane has it open over the first half of the song and
    // nearly shut over the second, and one note locks it nearly shut.
    let cutoff = InstrumentParam::Module {
        zone: FIRST,
        module: id!(ModuleId(2)),
        param: ModuleParam::Cutoff,
    };
    let score = over_the_song(cutoff, [12_000.0, 12_000.0, 300.0, 300.0]);
    let shut = [Lock::new(cutoff.into(), place(cutoff, 300.0))];
    let (mut free, mut locked) = (start(&score, &[]), start(&score, &shut));
    let bright = |pool: &mut Pool| brightness(&record(pool, &score, &bank, 960, LEAD));
    let (open, dull) = (bright(&mut free), bright(&mut locked));
    assert!(dull < open * 0.1, "{dull} against {open}");
    // The transport moves on within the first half: the lock holds.
    free.follow(&score, 1.0, BPM);
    locked.follow(&score, 1.0, BPM);
    assert!(bright(&mut locked) < open * 0.1);
    assert!(bright(&mut free) > open * 0.5);
    // Into the second half, the free note follows the lane shut, over the few
    // milliseconds a filter takes to move.
    free.follow(&score, 2.0, BPM);
    let closing = bright(&mut free);
    let closed = bright(&mut free);
    assert!(
        closing < open * 0.5 && closed < open * 0.1,
        "{closing} then {closed}"
    );

    // The cable from the oscillator: a lane has it carry everything over the first
    // half of the song and nothing over the second, and one note locks it to carry
    // nothing.
    let cable = InstrumentParam::Cable {
        zone: FIRST,
        cable: id!(CableId(1)),
    };
    let score = over_the_song(cable, [1.0, 1.0, 0.0, 0.0]);
    let nothing = [Lock::new(cable.into(), place(cable, 0.0))];
    let (mut free, mut locked) = (start(&score, &[]), start(&score, &nothing));
    let loud = |pool: &mut Pool| listen(pool, &score, ms(20.0)).rack(&score, LEAD);
    let carried = loud(&mut free);
    assert!(carried > 0.05);
    assert_eq!(loud(&mut locked), 0.0);
    free.follow(&score, 1.0, BPM);
    locked.follow(&score, 1.0, BPM);
    assert_eq!(loud(&mut locked), 0.0);
    assert!(loud(&mut free) > carried * 0.5);
    // The free note follows the lane down, over the glide a cable's amount moves by.
    free.follow(&score, 2.0, BPM);
    let falling = [loud(&mut free), loud(&mut free), loud(&mut free)];
    assert!(
        falling[0] < carried && falling[2] < carried * 0.01,
        "{falling:?}"
    );
}

#[test]
fn a_note_of_the_score_starts_where_the_lanes_are_and_a_hand_starts_as_written() {
    let (score, bank) = (song_that_fades(), SampleBank::default());
    let at = now(&score, &bank);
    let chord = tones(&[60]);
    let loud = |pool: &mut Pool| listen(pool, &score, ms(40.0)).rack(&score, LEAD);

    let mut early = pool();
    early.play(&at, &played(&score, LEAD, &chord));
    let mut late = pool();
    late.play(
        &at,
        &Played {
            position: 2.5,
            ..played(&score, LEAD, &chord)
        },
    );
    let (at_rest, low) = (loud(&mut early), loud(&mut late));
    assert!(low < at_rest * 0.1, "{low} against {at_rest}");

    let mut by_hand = pool();
    by_hand.hit(&at, LEAD, key(60), 0.8, 7, HELD);
    let written = loud(&mut by_hand);
    assert!(written > at_rest * 0.5, "{written} against {at_rest}");
}

#[test]
fn a_sounding_voice_keeps_time_with_the_tempo_it_is_told_of() {
    // A sine at one pitch, let through for the first half of every step by a square
    // wave that keeps time with the tempo.
    let carrier = VcoModule {
        waveform: Waveform::Sine,
        pitch_tracking: PitchTracking::Fixed,
        fixed_hz: 1_000.0,
        level: 0.8,
        ..VcoModule::default()
    };
    let clock = LfoModule {
        shape: LfoShape::Square,
        sync: true,
        division_steps: 1.0,
        retrigger: true,
        bipolar: false,
        ..LfoModule::default()
    };
    let gate = VcaModule {
        gain: 1.0,
        bias: 0.0,
    };
    let gated = build_zone(
        vec![
            module(1, "Carrier", ModuleKind::Vco(carrier)),
            module(2, "Clock", ModuleKind::Lfo(clock)),
            module(3, "Gate", ModuleKind::Vca(gate)),
            module(4, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 3, InPort::In, 1.0),
            cable(2, 2, 3, InPort::Cv, 1.0),
            cable(3, 3, 4, InPort::In, 1.0),
        ],
    );
    let score = song_with(Instrument::of(gated));
    let bank = SampleBank::default();
    let mut pool = pool();
    pool.key_down(&now(&score, &bank), LEAD, key(60), 1.0, 1);
    pool.follow(&score, 0.0, BPM);
    // How many times the gate opens in the next second.
    let openings = |pool: &mut Pool| {
        let heard = record(pool, &score, &bank, 48_000, LEAD);
        let mut open = heard
            .chunks(64)
            .map(|window| window.iter().any(|level| level.abs() > 0.1));
        let mut was = open.next().unwrap();
        open.filter(|&is| !std::mem::replace(&mut was, is) && is)
            .count()
    };

    // Three quarters of a step in, between two openings: at 120 a step is an eighth
    // of a second, and at 150 a tenth.
    record(&mut pool, &score, &bank, 4_500, LEAD);
    assert_eq!(openings(&mut pool), 8);
    pool.follow(&score, 0.0, Bpm::clamped(150.0));
    assert_eq!(openings(&mut pool), 10);
}

#[test]
fn a_sound_written_anew_drops_what_it_no_longer_has_and_is_followed() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let mut pool = pool();
    pool.key_down(&at, LEAD, key(60), 1.0, 1);
    pool.key_down(&at, KIT, key(KICK), 1.0, 2);
    assert_eq!(pool.sounding(), 2);

    // The lead's zone is silenced: its voice is let go the next time it follows.
    let mut silenced = short_zone();
    silenced.set_muted(true);
    let quiet = song_with(Instrument::of(silenced));
    pool.rewritten(quiet.sound());
    assert_eq!(pool.sounding(), 2);
    pool.follow(&quiet, 0.0, BPM);
    listen(&mut pool, &quiet, ms(100.0));
    assert_eq!(pool.sounding(), 1);

    // The kit is taken away: its voice stops at once, and its key is forgotten.
    let lead_alone = vec![rack(LEAD, "Lead", Instrument::of(short_zone()))];
    let alone = song(sound(lead_alone, 4)).finish().unwrap();
    pool.rewritten(alone.sound());
    assert_eq!(pool.sounding(), 0);
    let mut serial = 0;
    pool.key_up(&now(&alone, &bank), KIT, key(KICK), &mut serial);
    assert_eq!(pool.sounding(), 0);
}

#[test]
fn a_watched_zone_says_how_loud_its_modules_and_cables_are_and_no_other_does() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let mut pool = pool();
    pool.key_down(&at, LEAD, key(60), 1.0, 1);
    pool.key_down(&at, KIT, key(KICK), 1.0, 2);
    let mut block = super::Block::new();
    // The loudest each of the default synth's six modules and five cables was.
    let mut watched = |pool: &mut Pool, rack, zone| {
        let (mut modules, mut cables) = ([0.0_f32; 7], [0.0_f32; 6]);
        let mut heard = |what: Watched, peak: f32| match what {
            Watched::Module(module) => {
                let at = usize::from(module.get());
                modules[at] = modules[at].max(peak);
            }
            Watched::Cable(cable) => {
                let at = usize::from(cable.get());
                cables[at] = cables[at].max(peak);
            }
        };
        assert_no_heap_operations(|| {
            for _ in 0..24 {
                let watch = Watch {
                    rack,
                    zone,
                    heard: &mut heard,
                };
                pool.render(score.sound(), &bank, 64, &mut block, Some(watch));
            }
        });
        (modules, cables)
    };

    let (modules, cables) = watched(&mut pool, LEAD, FIRST);
    // The oscillator, the filter, the amplifier and the output carry sound, and so
    // do the cables between them and from the amplifier's envelope. The cable from
    // the filter's envelope is written to carry nothing.
    for module in [1, 2, 3, 6] {
        assert!(modules[module] > 0.05, "module {module}: {modules:?}");
    }
    assert!(cables[1..5].iter().all(|&peak| peak > 0.05), "{cables:?}");
    assert_eq!(cables[5], 0.0);

    // A zone or a rack that nothing plays says nothing.
    for (rack, zone) in [(LEAD, id!(ZoneId(2))), (ROOM, FIRST)] {
        let (modules, cables) = watched(&mut pool, rack, zone);
        assert_eq!((modules, cables), ([0.0; 7], [0.0; 6]));
    }
}

#[test]
fn no_more_voices_sound_than_there_are() {
    let score = song_with(Instrument::of(zone_gone_after(2_000.0)));
    let bank = SampleBank::default();
    let at = now(&score, &bank);
    let mut pool = pool();
    for note in 0..VOICES + 40 {
        pool.hit(&at, LEAD, key((note % 128) as u8), 1.0, note as u32, HELD);
        listen(&mut pool, &score, 8);
    }
    assert_eq!(pool.sounding(), VOICES);
    let heard = listen(&mut pool, &score, ms(10.0));
    assert!(heard.rack(&score, LEAD).is_finite() && heard.rack(&score, LEAD) > 0.0);
    pool.clear();
    assert_eq!(pool.sounding(), 0);
    assert_eq!(listen(&mut pool, &score, ms(10.0)).rack(&score, LEAD), 0.0);
}

#[test]
fn the_voices_are_played_followed_and_rendered_without_the_heap() {
    let (score, bank) = (song_that_fades(), SampleBank::default());
    let other = song_with(Instrument::of(mono(short_zone(), true)));
    let silenced = song(sound_under(racks(), muted(KIT), 4)).finish().unwrap();
    let preview = default_synth_zone();
    let ringing = song_with(Instrument::of(ringing_on(1.5)));
    let trial = kit();
    let chord = tones(&[60, 64, 67]);
    let locks = [lock(RackParam::Gain, -6.0), lock(RackParam::Cutoff, 900.0)];
    let mut pool = pool();
    let mut block = super::Block::new();
    assert_no_heap_operations(|| {
        let at = now(&score, &bank);
        let mut serial = 0;
        let note = Played {
            locks: &locks,
            ..played(&score, LEAD, &chord)
        };
        pool.play(&at, &note);
        pool.key_down(&at, LEAD, key(48), 0.7, 1);
        pool.key_down(&at, KIT, key(HAT_OPEN), 0.7, 2);
        pool.hit(&at, KIT, key(HAT_SHUT), 0.9, 3, HELD);
        pool.audition(&at, KIT, key(KICK), 0.9, 4, HELD);
        for step in 0..8 {
            pool.follow(
                &score,
                f64::from(step) * 0.5,
                Bpm::clamped(BPM.as_f64() + f64::from(step)),
            );
            // What is tried out on the kit goes to the preview while the kit is
            // muted.
            let heard = if step % 2 == 0 { &score } else { &silenced };
            for _ in 0..12 {
                pool.render(heard.sound(), &bank, 64, &mut block, None);
            }
        }
        pool.key_up(&at, LEAD, key(48), &mut serial);
        pool.audition_instrument(&at, &trial, key(KICK), 0.9, 5, HELD);
        pool.audition_sample(&at, &preview, 1.0, 6);
        pool.render(score.sound(), &bank, 64, &mut block, None);
        pool.stop_auditions();
        pool.render(score.sound(), &bank, 64, &mut block, None);
        // More notes than there are voices, those taken fading out.
        for _ in 0..VOICES / chord.len() + 4 {
            pool.play(&at, &note);
        }
        pool.render(score.sound(), &bank, 64, &mut block, None);
        pool.rewritten(other.sound());
        pool.follow(&other, 0.0, BPM);
        let elsewhere = now(&other, &bank);
        pool.key_down(&elsewhere, LEAD, key(48), 0.7, 7);
        pool.render(other.sound(), &bank, 64, &mut block, None);
        pool.key_down(&elsewhere, LEAD, key(50), 0.7, 8);
        pool.render(other.sound(), &bank, 64, &mut block, None);
        pool.release_keys();
        pool.clear();
        // A voice that rings on long after its note.
        pool.rewritten(ringing.sound());
        pool.hit(&now(&ringing, &bank), LEAD, key(60), 1.0, 9, HELD);
        for _ in 0..ms(2_400.0) / 64 {
            pool.render(ringing.sound(), &bank, 64, &mut block, None);
        }
        pool.clear();
    });
}

#[test]
fn a_sampler_struck_again_plays_its_sample_from_the_start_and_one_carried_on_plays_on() {
    // A ramp a second long, so what is heard says how far into the sample it is.
    let ramp = || {
        (0..48_000)
            .map(|i| i as f32 / 48_000.0)
            .collect::<Box<[f32]>>()
    };
    let zone = build_zone(
        vec![
            module(1, "Sampler", sampler(None, SamplerParams::default())),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    );
    let key_of = ModuleSampleKey {
        rack: LEAD,
        zone: ZoneId::new(1).unwrap(),
        module: m(1),
    };
    for legato in [false, true] {
        let score = song_with(zones([mono(zone.clone(), legato)]));
        let bank = SampleBank::from([(key_of, sample(48_000, ramp(), None))]);
        let mut pool = pool();
        pool.hit(&now(&score, &bank), LEAD, key(60), 1.0, 1, 1.0);
        let before = record(&mut pool, &score, &bank, 4_800, LEAD);
        // Struck again a tenth of a second in, while the first is held.
        pool.hit(&now(&score, &bank), LEAD, key(62), 1.0, 2, 1.0);
        let after = record(&mut pool, &score, &bank, 48, LEAD);
        let last = before[4_799];
        assert!(last > 0.05, "{last}");
        if legato {
            // It plays on from where it was, two semitones higher.
            assert!(
                (after[0] / last - 1.0).abs() < 0.01,
                "{last} then {}",
                after[0]
            );
            assert!(after[47] > after[0], "{after:?}");
        } else {
            // It plays again from the start of the sample.
            assert!(after[0].abs() < last * 0.01, "{last} then {}", after[0]);
            assert!(after[47] < last * 0.02, "{last} then {}", after[47]);
        }
    }
}

#[test]
fn a_note_struck_later_finds_a_free_running_lfo_where_the_frames_rendered_put_it() {
    // An LFO that runs free of the notes, straight to the output.
    let zone = build_zone(
        vec![
            module(
                1,
                "LFO",
                ModuleKind::Lfo(LfoModule {
                    rate_hz: 3.0,
                    retrigger: false,
                    ..LfoModule::default()
                }),
            ),
            module(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![cable(1, 1, 2, InPort::In, 1.0)],
    );
    let score = song_with(zones([zone]));
    let bank = SampleBank::default();
    let struck_at = |frames: u64, heard: usize| {
        let mut pool = pool();
        let at = Now {
            frames,
            ..now(&score, &bank)
        };
        pool.hit(&at, LEAD, key(60), 1.0, 1, 1.0);
        record(&mut pool, &score, &bank, heard, LEAD)
    };
    // Struck 6 000 frames on, it is where one struck at the start has got to by then.
    let from_start = struck_at(0, 7_000);
    let later = struck_at(6_000, 1_000);
    assert!(from_start[0].abs() < 1e-6);
    assert!(later[0].abs() > 0.1, "{}", later[0]);
    for (n, (a, b)) in later.iter().zip(&from_start[6_000..]).enumerate() {
        assert!((a - b).abs() < 1e-4, "frame {n}: {a} against {b}");
    }
}
