//! The voices as whoever plays them sees them: what is heard, where, and for how long.

use super::fixture::{
    empty_song, key, kit, listen, lock, ms, now, on_key, played, rack, racks, racks_with,
    short_zone, song, sound, tones, zone_gone_after, zones, BPM, FIRST, HAT_OPEN, HAT_SHUT, KICK,
    KIT, LEAD, ROOM,
};
use super::{Played, Pool, VOICES};
use crate::heap_probe::assert_no_heap_operations;
use crate::modular_voice::fixture::default_synth_zone;
use cadence_id::id;
use cadence_music::curve::ValueMode;
use cadence_playback::moving::Moving;
use cadence_playback::samples::SampleBank;
use cadence_playback::score::Lock;
use cadence_playback::score::Score;
use cadence_sound::control::{Control, InstrumentParam, MarkerRef};
use cadence_sound::instrument::{
    Instrument, ModuleParam, RackParam, SampleMarker, VoiceMode, Zone, ZoneParam,
};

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
    let quarter = cadence_dsp::math::db_to_lin(-12.0);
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
    let quarter = cadence_dsp::math::db_to_lin(-12.0);
    let (plain, locked) = (loud(&mut plain), loud(&mut locked));
    assert!(
        (locked / plain - quarter).abs() < 0.01,
        "{locked} / {plain}"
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
            pool.follow(&score, f64::from(step) * 0.5, BPM + f64::from(step));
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
        pool.forget_keys();
        pool.clear();
    });
}
