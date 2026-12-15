//! The voices as whoever plays them sees them: what is heard, where, and for how long.

use super::fixture::{
    empty_song, key, kit, listen, lock, ms, now, on_key, played, rack, racks, racks_with, record,
    short_zone, slot, song, sound, tones, zone_gone_after, zones, BPM, FIRST, HAT_OPEN, HAT_SHUT,
    KICK, KIT, LEAD, ROOM,
};
use super::{Played, Pool, Watch, VOICES};
use crate::heap_probe::assert_no_heap_operations;
use crate::modular_voice::fixture::{
    adjust, build_zone, cable, default_synth_zone, dft_power, module, sample, sampler,
};
use crate::modular_voice::Watched;
use cadence_dsp::osc::Waveform;
use cadence_dsp::tempo::Bpm;
use cadence_id::id;
use cadence_music::curve::ValueMode;
use cadence_playback::moving::Moving;
use cadence_playback::samples::SampleBank;
use cadence_playback::score::Lock;
use cadence_playback::score::Score;
use cadence_sound::control::{Control, InstrumentParam, MarkerRef};
use cadence_sound::instrument::{
    InPort, Instrument, LfoModule, LfoShape, ModuleKind, ModuleParam, OutModule, PitchTracking,
    RackParam, SampleMarker, SamplerParams, VcaModule, VcoModule, VoiceMode, Zone, ZoneParam,
};
use cadence_sound::sample::ModuleSampleKey;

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

#[test]
fn a_note_of_the_score_is_heard_on_its_rack_and_its_scope_until_it_ends() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let mut pool = pool();
    assert_eq!(pool.sounding(), 0);
    pool.play(&now(&score, &bank), &played(&score, LEAD, &tones(&[60])));
    assert_eq!(pool.sounding(), 1);

    let heard = listen(&mut pool, &score, ms(50.0), false);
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
    listen(&mut pool, &score, ms(400.0), false);
    assert_eq!(pool.sounding(), 0);
    let after = listen(&mut pool, &score, ms(10.0), false);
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
    pool.hit(&at, ROOM, key(60), 1.0, 1);
    pool.audition(&at, ROOM, key(60), 1.0, 1);
    // No zone of the kit answers to middle C.
    pool.hit(&at, KIT, key(60), 1.0, 1);
    assert_eq!(pool.sounding(), 0);
    assert!(!pool.is_auditioning());
}

#[test]
fn a_note_plays_every_zone_that_answers_but_a_silenced_one() {
    let mut silenced = short_zone();
    silenced.set_muted(true);
    let score = song_with(zones([short_zone(), short_zone(), silenced]));
    let bank = SampleBank::default();
    let at = now(&score, &bank);
    let mut pool = pool();
    pool.hit(&at, LEAD, key(60), 1.0, 1);
    assert_eq!(pool.sounding(), 2);

    // Something tried out plays the silenced zone too.
    let mut pool = self::pool();
    pool.audition(&at, LEAD, key(60), 1.0, 1);
    assert_eq!(pool.sounding(), 3);

    // A soloed zone plays though it is silenced, and nothing beside it does.
    let mut soloed = short_zone();
    soloed.set_muted(true);
    soloed.set_solo(true);
    let score = song_with(zones([short_zone(), soloed]));
    let mut pool = self::pool();
    pool.hit(&now(&score, &bank), LEAD, key(60), 1.0, 1);
    assert_eq!(pool.sounding(), 1);

    // Nor does anything beside a soloed zone that the key does not reach.
    let mut elsewhere = on_key(short_zone(), 100, None);
    elsewhere.set_solo(true);
    let score = song_with(zones([short_zone(), elsewhere]));
    let mut pool = self::pool();
    pool.hit(&now(&score, &bank), LEAD, key(60), 1.0, 1);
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
        pool.hit(&at, KIT, key(HAT_OPEN), 1.0, 1);
        pool.hit(&at, LEAD, key(HAT_OPEN), 1.0, 2);
        listen(pool, &score, ms(50.0), false);
    };

    // Left alone, both ring on long after they were let go.
    let mut pool = pool();
    open_hat_and_lead(&mut pool);
    listen(&mut pool, &score, ms(600.0), false);
    assert_eq!(pool.sounding(), 2);

    // The kick is in no group and chokes nothing.
    pool.hit(&at, KIT, key(KICK), 1.0, 3);
    listen(&mut pool, &score, ms(600.0), false);
    assert_eq!(pool.sounding(), 2);

    // The shut hat cuts the open hat short, and leaves the lead.
    let mut pool = self::pool();
    open_hat_and_lead(&mut pool);
    pool.hit(&at, KIT, key(HAT_SHUT), 1.0, 3);
    listen(&mut pool, &score, ms(600.0), false);
    assert_eq!(pool.sounding(), 1);
    let left = listen(&mut pool, &score, ms(10.0), false);
    assert!(left.rack(&score, LEAD) > 0.0);
    assert_eq!(left.rack(&score, KIT), 0.0);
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
    pool.hit(&now(&score, &bank), LEAD, key(HAT_OPEN), 1.0, 1);
    listen(&mut pool, &score, ms(600.0), false);
    assert_eq!(pool.sounding(), 2);

    // The next note chokes both, and its own two ring.
    pool.hit(&now(&score, &bank), LEAD, key(HAT_OPEN), 1.0, 2);
    assert_eq!(pool.sounding(), 4);
    listen(&mut pool, &score, ms(600.0), false);
    assert_eq!(pool.sounding(), 2);
}

#[test]
fn a_zone_played_one_note_at_a_time_keeps_one_voice() {
    let bank = SampleBank::default();
    let many = song_with(Instrument::of(short_zone()));
    let mut pool = pool();
    pool.hit(&now(&many, &bank), LEAD, key(60), 1.0, 1);
    pool.hit(&now(&many, &bank), LEAD, key(64), 1.0, 2);
    assert_eq!(pool.sounding(), 2);

    for legato in [false, true] {
        let one = song_with(Instrument::of(mono(short_zone(), legato)));
        let mut pool = self::pool();
        pool.hit(&now(&one, &bank), LEAD, key(60), 1.0, 1);
        listen(&mut pool, &one, ms(20.0), false);
        pool.hit(&now(&one, &bank), LEAD, key(64), 1.0, 2);
        assert_eq!(pool.sounding(), 1);
        // The note that took over is heard from the first frame, where a voice from
        // rest would only be starting to speak.
        let taken_over = listen(&mut pool, &one, 8, false);
        assert!(taken_over.rack(&one, LEAD) > 0.01);
    }
}

#[test]
fn a_key_holds_its_note_until_it_comes_up() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let mut pool = pool();
    pool.key_down(&at, LEAD, key(60), 1.0, 1);
    listen(&mut pool, &score, ms(2_000.0), false);
    assert_eq!(pool.sounding(), 1);

    let mut serial = 10;
    pool.key_up(&at, LEAD, key(61), &mut serial);
    listen(&mut pool, &score, ms(100.0), false);
    assert_eq!(pool.sounding(), 1);

    pool.key_up(&at, LEAD, key(60), &mut serial);
    listen(&mut pool, &score, ms(100.0), false);
    assert_eq!(pool.sounding(), 0);
    assert_eq!(serial, 10);
}

#[test]
fn a_key_struck_again_lets_go_of_the_note_it_held() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let mut pool = pool();
    pool.key_down(&at, LEAD, key(60), 1.0, 1);
    listen(&mut pool, &score, ms(50.0), false);
    pool.key_down(&at, LEAD, key(60), 1.0, 2);
    assert_eq!(pool.sounding(), 2);
    listen(&mut pool, &score, ms(100.0), false);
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
        listen(&mut pool, &score, ms(200.0), false);
        assert_eq!(pool.sounding(), 1);
    }
    assert_eq!(serial, 2);
    pool.key_up(&at, LEAD, key(60), &mut serial);
    listen(&mut pool, &score, ms(200.0), false);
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
    listen(&mut pool, &score, ms(200.0), false);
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
    listen(&mut pool, &score, ms(60.0), false);
    assert_eq!(pool.sounding(), 1);
}

#[test]
fn what_is_tried_out_on_a_silenced_rack_is_heard_on_the_preview_and_seen_on_the_rack() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let mut pool = pool();
    pool.audition(&at, LEAD, key(60), 1.0, 1);
    assert!(pool.is_auditioning());
    let heard = listen(&mut pool, &score, ms(20.0), true);
    assert_eq!(heard.rack(&score, LEAD), 0.0);
    assert!(heard.preview > 0.01 && heard.scope(&score, LEAD) > 0.01);

    // On a rack that is heard it sounds through the rack.
    let heard = listen(&mut pool, &score, ms(20.0), false);
    assert!(heard.rack(&score, LEAD) > 0.01);
    assert_eq!(heard.preview, 0.0);

    // A note of the score on the silenced rack is not the preview's.
    let mut pool = self::pool();
    pool.play(&at, &played(&score, LEAD, &tones(&[60])));
    let heard = listen(&mut pool, &score, ms(20.0), true);
    assert!(heard.rack(&score, LEAD) > 0.01);
    assert_eq!(heard.preview, 0.0);
    assert!(!pool.is_auditioning());
}

#[test]
fn trying_something_out_stops_what_was_being_tried() {
    let score = song_with(Instrument::of(zone_gone_after(2_000.0)));
    let bank = SampleBank::default();
    let at = now(&score, &bank);
    let mut pool = pool();
    pool.audition(&at, LEAD, key(60), 1.0, 1);
    pool.hit(&at, LEAD, key(72), 1.0, 2);
    pool.audition(&at, LEAD, key(64), 1.0, 3);
    assert_eq!(pool.sounding(), 3);

    // Told to stop, it rings out and is no longer being tried; what a hand played
    // is left alone.
    pool.stop_auditions();
    assert!(!pool.is_auditioning());
    assert_eq!(pool.sounding(), 3);
}

#[test]
fn something_tried_out_is_held_until_it_has_opened_and_is_being_tried_until_its_tail_is_over() {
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
    pool.audition(&now(&score, &bank), LEAD, key(60), 0.9, 1);
    let loudest_of_next = |pool: &mut Pool, milliseconds| {
        listen(pool, &score, ms(milliseconds), false).rack(&score, LEAD)
    };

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
            pool.hit(&at, LEAD, key(note), 1.0, seed + nth as u32);
        }
    };
    chord(&mut pool, 1);
    assert_eq!(pool.sounding(), 3);
    assert!(!pool.is_auditioning());

    // Struck while something is tried out, they leave it sounding and being tried.
    pool.audition(&at, LEAD, key(48), 1.0, 9);
    chord(&mut pool, 10);
    assert_eq!(pool.sounding(), 7);
    assert!(pool.is_auditioning());
}

#[test]
fn what_is_not_in_the_song_is_tried_out_on_the_preview_alone() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let mut pool = pool();
    pool.audition_instrument(&at, &kit(), key(KICK), 0.9, 1);
    assert!(pool.is_auditioning());
    assert_eq!(pool.sounding(), 1);
    let heard = listen(&mut pool, &score, ms(20.0), false);
    assert!(heard.preview > 0.01);
    for rack in [LEAD, ROOM, KIT] {
        assert_eq!(
            (heard.rack(&score, rack), heard.scope(&score, rack)),
            (0.0, 0.0)
        );
    }

    // A key no zone answers to plays the first zone at its own root.
    pool.audition_instrument(&at, &kit(), key(100), 0.9, 2);
    assert_eq!(pool.sounding(), 1);
    assert!(listen(&mut pool, &score, ms(20.0), false).preview > 0.01);

    // A zone by itself, and it stops at once when told to.
    pool.audition_sample(&at, &default_synth_zone(), key(60), 3);
    assert_eq!(pool.sounding(), 1);
    assert!(listen(&mut pool, &score, ms(20.0), false).preview > 0.01);
    pool.stop_auditions();
    assert_eq!(pool.sounding(), 0);
    assert_eq!(listen(&mut pool, &score, ms(20.0), false).preview, 0.0);
}

#[test]
fn a_lock_sets_a_note_apart_and_holds_what_it_set() {
    let (score, bank) = (song_that_fades(), SampleBank::default());
    let at = now(&score, &bank);
    let chord = tones(&[60]);
    let loud = |pool: &mut Pool| listen(pool, &score, ms(40.0), false).rack(&score, LEAD);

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
    listen(&mut free, &score, ms(20.0), false);
    listen(&mut held, &score, ms(20.0), false);
    let (followed, stayed) = (loud(&mut free), loud(&mut held));
    assert!(followed < locked * 0.5, "{followed} against {locked}");
    assert!(stayed > locked * 0.5, "{stayed} against {locked}");
}

#[test]
fn a_lock_on_what_its_zone_no_longer_has_is_passed_over() {
    let (score, bank) = (empty_song(), SampleBank::default());
    let at = now(&score, &bank);
    let chord = tones(&[60]);
    let loud = |pool: &mut Pool| listen(pool, &score, ms(40.0), false).rack(&score, LEAD);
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
        let samples = crate::modular_voice::Samples {
            bank: &bank,
            preview: None,
        };
        for (hit, peak) in peaks.iter_mut().enumerate() {
            let held: &[Lock] = if hit == 1 { &locks } else { &[] };
            let note = Played {
                locks: held,
                ..played(&score, LEAD, &chord)
            };
            pool.play(&now(&score, &bank), &note);
            for _ in 0..40 {
                pool.render(score.sound(), samples, 64, |_| true, &mut block, None);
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
    listen(&mut pool, &score, ms(100.0), false);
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
    let [left, right] = listen(&mut pool, &score, ms(40.0), false).sides(&score, LEAD);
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
    let [left, right] = listen(&mut pool, &centred, ms(40.0), false).sides(&centred, LEAD);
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
    let loud = |pool: &mut Pool| listen(pool, &score, ms(20.0), false).rack(&score, LEAD);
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
    let loud = |pool: &mut Pool| listen(pool, &score, ms(40.0), false).rack(&score, LEAD);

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
    by_hand.hit(&at, LEAD, key(60), 0.8, 7);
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
    listen(&mut pool, &quiet, ms(100.0), false);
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
    let samples = crate::modular_voice::Samples {
        bank: &bank,
        preview: None,
    };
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
                pool.render(
                    score.sound(),
                    samples,
                    64,
                    |_| true,
                    &mut block,
                    Some(watch),
                );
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
        pool.hit(&at, LEAD, key((note % 128) as u8), 1.0, note as u32);
        listen(&mut pool, &score, 8, false);
    }
    assert_eq!(pool.sounding(), VOICES);
    let heard = listen(&mut pool, &score, ms(10.0), false);
    assert!(heard.rack(&score, LEAD).is_finite() && heard.rack(&score, LEAD) > 0.0);
    pool.clear();
    assert_eq!(pool.sounding(), 0);
    assert_eq!(
        listen(&mut pool, &score, ms(10.0), false).rack(&score, LEAD),
        0.0
    );
}

#[test]
fn the_voices_are_played_followed_and_rendered_without_the_heap() {
    let (score, bank) = (song_that_fades(), SampleBank::default());
    let other = song_with(Instrument::of(mono(short_zone(), true)));
    let preview = default_synth_zone();
    let trial = kit();
    let chord = tones(&[60, 64, 67]);
    let locks = [lock(RackParam::Gain, -6.0), lock(RackParam::Cutoff, 900.0)];
    let mut pool = pool();
    let mut block = super::Block::new();
    assert_no_heap_operations(|| {
        let at = now(&score, &bank);
        let samples = crate::modular_voice::Samples {
            bank: &bank,
            preview: None,
        };
        let mut serial = 0;
        let note = Played {
            locks: &locks,
            ..played(&score, LEAD, &chord)
        };
        pool.play(&at, &note);
        pool.key_down(&at, LEAD, key(48), 0.7, 1);
        pool.key_down(&at, KIT, key(HAT_OPEN), 0.7, 2);
        pool.hit(&at, KIT, key(HAT_SHUT), 0.9, 3);
        pool.audition(&at, KIT, key(KICK), 0.9, 4);
        for step in 0..8 {
            pool.follow(
                &score,
                f64::from(step) * 0.5,
                Bpm::clamped(BPM.as_f64() + f64::from(step)),
            );
            for _ in 0..12 {
                pool.render(
                    score.sound(),
                    samples,
                    64,
                    |_| step % 2 == 0,
                    &mut block,
                    None,
                );
            }
        }
        pool.key_up(&at, LEAD, key(48), &mut serial);
        pool.audition_instrument(&at, &trial, key(KICK), 0.9, 5);
        pool.audition_sample(&at, &preview, key(60), 6);
        pool.stop_auditions();
        pool.rewritten(other.sound());
        pool.follow(&other, 0.0, BPM);
        pool.render(other.sound(), samples, 64, |_| true, &mut block, None);
        pool.release_keys();
        pool.clear();
    });
}
