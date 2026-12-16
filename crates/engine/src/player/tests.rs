use super::Player;
use crate::voices::fixture::{
    first_heard, kit, racks, racks_with, short_zone, song, sound, sound_under, step_frames, tones,
    write, zone_gone_after, BPM, KICK, KIT, LEAD, RATE,
};
use cadence_dsp::dynamics::{limiter_lookahead_frames, LimiterPatch};
use cadence_dsp::env::{CompiledFilterPattern, MAX_FILTER_ENV_STEPS};
use cadence_dsp::filter::FilterPatch;
use cadence_dsp::rate::AUDIO_SUB_BLOCK_FRAMES;
use cadence_dsp::tempo::Bpm;
use cadence_id::{id, LaneId};
use cadence_music::curve::ValueMode;
use cadence_music::note::{Lateness, Offset};
use cadence_music::time::EndRule;
use cadence_playback::moving::Moving;
use cadence_playback::samples::SampleBank;
use cadence_playback::score::{Builder, Score, Span, Start, Tempo};
use cadence_playback::sound::Sound;
use cadence_sound::control::InstrumentParam;
use cadence_sound::instrument::{EnvModule, Instrument, LfoModule, RackParam};
use cadence_sound::mixer::{
    Duck, EffectDevice, EffectKind, FilterEffect, LiveFlags, Mixer, MixerName, MixerParam, ModKind,
    ModLink, ModTarget, Modulator, Rack, Strip, StripParam, StripRef,
};
use cadence_testkit::heap_probe::assert_no_heap_operations;
use std::sync::Arc;

const KICKS: LaneId = id!(LaneId(1));

/// A player of a score with no samples.
fn player(score: Score) -> Player {
    Player::new(score, SampleBank::default(), RATE)
}

/// The next frames of a player, asked for so many at a time.
fn hear(player: &mut Player, frames: usize, at_a_time: usize) -> Vec<[f32; 2]> {
    let mut heard = vec![[0.0; 2]; frames];
    for asked in heard.chunks_mut(at_a_time) {
        player.render(asked);
    }
    heard
}

/// The level of the loudest frame of some.
fn loudest(heard: &[[f32; 2]]) -> f32 {
    let level = |frame: &[f32; 2]| frame[0].abs().max(frame[1].abs());
    heard.iter().map(level).fold(0.0, f32::max)
}

/// So many steps as frames.
fn steps(steps: f64) -> usize {
    (steps * step_frames()).round() as usize
}

/// Whether sound starts within a few frames of a place.
#[track_caller]
fn assert_starts_at(heard: &[[f32; 2]], frame: usize) {
    let started = first_heard(heard);
    let near = started.is_some_and(|started| (frame..frame + 4).contains(&started));
    assert!(near, "sound started at {started:?}, not at {frame}");
}

/// A looping song of four steps with a note of the lead at one of them.
fn song_with_a_note(slot: usize, within: f32) -> Score {
    let mut score = song(sound(racks(), 4));
    write(&mut score, slot, LEAD, within, &[60]);
    score.finish().expect("a score")
}

#[test]
fn a_note_is_heard_from_the_frame_its_step_begins() {
    let mut player = player(song_with_a_note(2, 0.0));
    player.play(0, None);

    assert!(player.is_playing());
    assert_starts_at(&hear(&mut player, steps(4.0), 64), steps(2.0));
}

#[test]
fn nothing_of_the_score_is_played_until_the_transport_is_started() {
    let mut player = player(song_with_a_note(0, 0.0));

    assert!(!player.is_playing());
    assert_eq!(first_heard(&hear(&mut player, steps(4.0), 64)), None);
    assert_eq!(player.position(), 0.0);
    assert!(player.render_run().is_none());
}

#[test]
fn a_note_written_partway_into_a_step_starts_on_its_frame() {
    let mut player = player(song_with_a_note(1, 0.5));
    player.play(0, None);

    assert_starts_at(&hear(&mut player, steps(4.0), 64), steps(1.5));
}

/// A song of so many steps that ends as `end` says, with a note of the lead written on
/// each of some steps, starting so far past the start of its step.
fn song_of_late_notes(end: EndRule, steps: usize, notes: &[(usize, f32)]) -> Score {
    let span = Span::Song { end };
    let sound = sound(racks(), steps);
    let mut score = Builder::new(span, steps, Tempo::steady(BPM), sound, []).expect("a score");
    for &(slot, start) in notes {
        let start = match Offset::new(start) {
            Some(offset) => Start::on_time(offset),
            // Played late by a feel, past the end of its step.
            None => {
                let late = Lateness::clamped(0.4);
                Start::played(Offset::new(start - 0.4).expect("a place"), late)
            }
        };
        let note = score.play(slot, LEAD, None, start, tones(&[60]), &[]);
        note.expect("a note the score takes");
    }
    score.finish().expect("a score")
}

/// Each frame a note is heard from after a stretch of silence.
fn starts(heard: &[[f32; 2]]) -> Vec<usize> {
    // Longer than a tone is ever quiet within itself, and shorter than between notes.
    const QUIET: usize = 200;
    let mut starts = Vec::new();
    let mut quiet = QUIET;
    for (at, frame) in heard.iter().enumerate() {
        if frame[0].abs().max(frame[1].abs()) > 1e-5 {
            if quiet >= QUIET {
                starts.push(at);
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    starts
}

/// Whether notes start where they should, each within a few frames.
#[track_caller]
fn assert_notes_start_at(heard: &[[f32; 2]], at: &[f64]) {
    let started = starts(heard);
    let near = started.len() == at.len()
        && started
            .iter()
            .zip(at)
            .all(|(&started, &at)| (steps(at)..steps(at) + 4).contains(&started));
    let at: Vec<usize> = at.iter().map(|&at| steps(at)).collect();
    assert!(near, "notes started at {started:?}, not at {at:?}");
}

#[test]
fn a_note_played_past_the_end_of_a_rounds_last_step_starts_each_round_after_the_first() {
    // A round of two steps, the second of which a feel plays so late that its note
    // falls into whatever comes next.
    let mut player = player(song_of_late_notes(EndRule::Loop, 2, &[(1, 1.2)]));
    player.play(0, None);

    assert_notes_start_at(&hear(&mut player, steps(6.5), 64), &[2.2, 4.2, 6.2]);
}

#[test]
fn a_note_written_late_in_a_step_played_on_time_starts_once_each_time_round() {
    let mut player = player(song_of_late_notes(EndRule::Loop, 2, &[(0, 0.8)]));
    player.play(0, None);

    assert_notes_start_at(&hear(&mut player, steps(6.0), 64), &[0.8, 2.8, 4.8]);
}

#[test]
fn a_song_that_plays_on_has_its_last_steps_late_note_after_its_end_and_none_at_its_start() {
    let mut player = player(song_of_late_notes(EndRule::Continue, 4, &[(3, 1.2)]));
    player.play(0, None);

    assert_notes_start_at(&hear(&mut player, steps(6.0), 64), &[4.2]);
}

#[test]
fn a_song_that_stops_drops_the_note_its_last_step_plays_past_its_end() {
    let notes = [(0, 0.0), (3, 1.2)];
    let mut player = player(song_of_late_notes(EndRule::Stop, 4, &notes));
    player.play(0, None);

    assert_notes_start_at(&hear(&mut player, steps(6.0), 64), &[0.0]);
    assert!(!player.is_playing());
}

#[test]
fn moving_or_stopping_the_transport_drops_a_note_waiting_in_the_next_step() {
    let song = song_of_late_notes(EndRule::Loop, 4, &[(1, 1.3)]);
    // Before the step it starts in begins, and once it has.
    for waited in [1.9, 2.25] {
        let mut moved = player(song.clone());
        moved.play(0, None);
        hear(&mut moved, steps(waited), 64);
        moved.play(0, None);
        // Moving takes hold with the next run of frames, a block's worth at most
        // after those already given: from there only the note of the new pass starts.
        let started = starts(&hear(&mut moved, steps(3.0), 64));
        let new_pass = steps(2.3)..steps(2.3) + AUDIO_SUB_BLOCK_FRAMES + 4;
        assert!(
            started.len() == 1 && new_pass.contains(&started[0]),
            "{started:?}"
        );

        let mut stopped = player(song.clone());
        stopped.play(0, None);
        hear(&mut stopped, steps(waited), 64);
        stopped.stop();
        assert_notes_start_at(&hear(&mut stopped, steps(2.0), 64), &[]);
    }
}

#[test]
fn playing_starts_at_the_step_it_is_told_and_says_where_it_is() {
    let mut player = player(song_with_a_note(2, 0.0));
    player.play(2, None);

    let heard = hear(&mut player, steps(0.5), 64);

    assert_starts_at(&heard, 0);
    assert!(
        (player.position() - 2.5).abs() < 0.02,
        "{}",
        player.position()
    );
}

/// A strip whose limiter looks ahead, and whose fader an envelope pulls down on
/// every note that sounds through it.
fn strip_looking_ahead() -> Strip {
    let name = |name| MixerName::new(name).expect("a short name");
    let limiter = EffectKind::Limiter(LimiterPatch::default());
    let limiter = EffectDevice::new(id!(EffectId(2)), name("Limiter"), false, limiter);
    let env = ModKind::Env(EnvModule {
        attack_ms: 0.1,
        sustain: 0.5,
        release_ms: 20.0,
        ..EnvModule::default()
    });
    let by = id!(ModulatorId(1));
    let modulator = Modulator::new(by, name("Env"), env, false, None);
    let fader = ModTarget::Strip {
        param: StripParam::Gain,
    };
    let link = ModLink::new(id!(LinkId(1)), by, fader, -0.5).expect("a link");
    let chain = vec![limiter.expect("settings of the kind")];
    let modulators = vec![modulator.expect("a modulator")];
    Strip::new(name("Lead"), chain, modulators, vec![link], 1.0, 0.0).expect("a strip")
}

/// A song of four steps in which the lead plays every step, some of its notes
/// partway in, while its level moves. The lead's strip looks ahead and is pulled
/// down by its notes, and the master keeps time.
fn busy_song() -> Score {
    let mut racks = racks();
    let lead = Some(Instrument::of(short_zone()));
    let lead = Rack::new(
        LEAD,
        strip_looking_ahead(),
        lead,
        StripRef::Master,
        Vec::new(),
    );
    racks[0] = lead.expect("a rack");
    let mixer = Mixer::new(master_keeping_time(), racks, Vec::new());
    let flags = LiveFlags::default();
    let sound = Sound::new(mixer.expect("a mixer"), flags, every_other_step(), 4, Err);
    let mut sound = sound.expect("nothing followed");
    let gain = RackParam::Gain;
    let along = |db| gain.spec().normalize(db);
    let moving = Moving::new(
        ValueMode::Ramp,
        [along(0.0), along(-12.0), along(-3.0), along(-24.0)],
    );
    let driven = sound.drive(LEAD, InstrumentParam::Rack { param: gain }, moving.unwrap());
    driven.unwrap();
    let mut score = song(sound);
    for (slot, within) in [(0, 0.0), (1, 0.3), (2, 0.0), (3, 0.7)] {
        write(&mut score, slot, LEAD, within, &[60, 64]);
        write(&mut score, slot, KIT, 0.0, &[KICK]);
    }
    score.finish().expect("a score")
}

#[test]
fn what_is_heard_does_not_depend_on_how_many_frames_are_asked_for_at_a_time() {
    let heard_by = |at_a_time| {
        let mut player = player(busy_song());
        player.play(0, None);
        hear(&mut player, steps(6.0), at_a_time)
    };

    let whole = heard_by(steps(6.0));

    assert!(first_heard(&whole).is_some());
    for at_a_time in [1, 7, 64, 1_000] {
        assert!(heard_by(at_a_time) == whole, "{at_a_time} frames at a time");
    }
}

#[test]
fn what_a_lane_moves_is_followed_as_the_transport_goes() {
    let mut sound = sound(racks(), 4);
    let gain = RackParam::Gain;
    let (rest, low) = (gain.spec().normalize(0.0), gain.spec().normalize(-24.0));
    let fading = Moving::new(ValueMode::Hold, [rest, rest, low, low]).unwrap();
    let driven = sound.drive(LEAD, InstrumentParam::Rack { param: gain }, fading);
    driven.unwrap();
    let mut score = song(sound);
    write(&mut score, 1, LEAD, 0.0, &[60]);
    write(&mut score, 3, LEAD, 0.0, &[60]);
    let mut player = player(score.finish().expect("a score"));
    player.play(0, None);

    let heard = hear(&mut player, steps(4.0), 64);

    let (at_rest, low) = (
        loudest(&heard[steps(1.0)..steps(2.0)]),
        loudest(&heard[steps(3.0)..]),
    );
    assert!(
        at_rest > 0.01 && low < 0.2 * at_rest,
        "{at_rest} then {low}"
    );
}

/// The song with a note at its third step, ending as `end` says.
fn song_ending(end: EndRule) -> Score {
    let span = Span::Song { end };
    let sound = sound(racks(), 4);
    let mut score = Builder::new(span, 4, Tempo::steady(BPM), sound, []).expect("a score");
    write(&mut score, 2, LEAD, 0.0, &[60]);
    score.finish().expect("a score")
}

#[test]
fn a_song_that_loops_plays_on_and_one_that_stops_comes_to_rest_at_its_start() {
    let mut looping = player(song_ending(EndRule::Loop));
    looping.play(0, None);
    hear(&mut looping, steps(5.0), 64);
    assert_starts_at(&hear(&mut looping, steps(3.0), 64), steps(1.0));
    assert!(looping.is_playing());

    let mut stopping = player(song_ending(EndRule::Stop));
    stopping.play(0, None);
    hear(&mut stopping, steps(5.0), 64);
    assert!(!stopping.is_playing());
    assert_eq!(stopping.position(), 0.0);
    assert_eq!(first_heard(&hear(&mut stopping, steps(3.0), 64)), None);
}

#[test]
fn playing_until_a_step_stops_there_with_exactly_the_frames_of_the_steps_before_it() {
    let mut player = player(song_with_a_note(2, 0.0));
    player.play(1, Some(3));

    let mut heard = Vec::new();
    while let Some(run) = player.render_run() {
        heard.extend_from_slice(run);
    }

    assert!(
        heard.len().abs_diff(steps(2.0)) <= 1,
        "{} frames",
        heard.len()
    );
    assert_starts_at(&heard, steps(1.0));
    assert!(!player.is_playing());
    assert_eq!(player.position(), 3.0);
    assert!(player.render_run().is_none());
}

/// A song in which the lead plays every step while a lane moves its fader.
fn lead_under_a_fader(mode: ValueMode, fader: [f32; 4]) -> Score {
    let mut sound = sound(racks(), 4);
    let target = MixerParam::Strip {
        strip: StripRef::Rack(LEAD),
        param: StripParam::Gain,
    };
    let moved = Moving::new(mode, fader).unwrap();
    sound.drive_mixer(target, moved).unwrap();
    let mut score = song(sound);
    for slot in 0..4 {
        write(&mut score, slot, LEAD, 0.0, &[60]);
    }
    score.finish().expect("a score")
}

#[test]
fn a_value_held_for_a_step_is_read_as_the_step_begins() {
    let mut player = player(lead_under_a_fader(ValueMode::Hold, [0.0, 0.0, 1.0, 1.0]));
    player.play(0, None);

    let started = first_heard(&hear(&mut player, steps(3.0), 64));

    let on_time = steps(2.0)..steps(2.0) + 10;
    assert!(
        started.is_some_and(|at| on_time.contains(&at)),
        "{started:?}"
    );
}

#[test]
fn a_value_that_ramps_is_followed_within_its_step() {
    let late_in_the_first_step = |fader| {
        let mut player = player(lead_under_a_fader(ValueMode::Ramp, fader));
        player.play(0, None);
        loudest(&hear(&mut player, steps(1.0), 64)[steps(0.75)..])
    };

    let level = late_in_the_first_step([1.0; 4]);
    let falling = late_in_the_first_step([1.0, 0.0, 0.0, 0.0]);

    assert!(
        level > 0.01 && falling < 0.5 * level,
        "{level} then {falling}"
    );
}

/// A song in which the lead holds a chord while its level and its fader move, and
/// the kit, which is muted, plays a note so far into the first step.
fn moving_lead_beside_a_muted_kit(within: f32) -> Score {
    let mut flags = LiveFlags::default();
    flags.set_strip_muted(StripRef::Rack(KIT), true);
    let mut sound = sound_under(racks(), flags, 4);
    let gain = RackParam::Gain;
    let level = [0.0, -18.0, -6.0, -24.0].map(|db| gain.spec().normalize(db));
    let level = Moving::new(ValueMode::Ramp, level).unwrap();
    let driven = sound.drive(LEAD, InstrumentParam::Rack { param: gain }, level);
    driven.unwrap();
    let fader = MixerParam::Strip {
        strip: StripRef::Rack(LEAD),
        param: StripParam::Gain,
    };
    let moved = Moving::new(ValueMode::Ramp, [1.0, 0.2, 0.8, 0.1]).unwrap();
    sound.drive_mixer(fader, moved).unwrap();
    let mut score = song(sound);
    write(&mut score, 0, LEAD, 0.0, &[60, 64]);
    write(&mut score, 0, KIT, within, &[KICK]);
    score.finish().expect("a score")
}

#[test]
fn what_moves_is_read_at_the_same_frames_whatever_notes_fall_between() {
    let heard_with = |within| {
        let mut player = player(moving_lead_beside_a_muted_kit(within));
        player.play(0, None);
        hear(&mut player, steps(3.0), 64)
    };

    let plain = heard_with(0.0);

    assert!(first_heard(&plain).is_some());
    for within in [0.003, 0.31, 0.77] {
        assert!(heard_with(within) == plain, "a note {within} into the step");
    }
}

/// A song in which the lead holds a chord under a fader that an LFO running free of
/// the notes moves, beside the kit, which is muted, looks ahead, and has its fader
/// moved by an envelope with every note through it. The kit plays a note `within`
/// each step when there is one.
fn freely_moved_lead_beside_a_muted_kit(within: Option<f32>) -> Score {
    let name = |name| MixerName::new(name).expect("a short name");
    let moved = |kind, chain| {
        let by = id!(ModulatorId(1));
        let modulator = Modulator::new(by, name("Mod"), kind, false, None);
        let fader = ModTarget::Strip {
            param: StripParam::Gain,
        };
        let link = ModLink::new(id!(LinkId(1)), by, fader, -0.5).expect("a link");
        let modulators = vec![modulator.expect("a modulator")];
        Strip::new(name("Strip"), chain, modulators, vec![link], 1.0, 0.0).expect("a strip")
    };
    let free = ModKind::Lfo(LfoModule {
        rate_hz: 10.0,
        retrigger: false,
        ..LfoModule::default()
    });
    let lead = Instrument::of(zone_gone_after(2_000.0));
    let lead = Rack::new(
        LEAD,
        moved(free, Vec::new()),
        Some(lead),
        StripRef::Master,
        vec![],
    );
    let limiter = EffectKind::Limiter(LimiterPatch::default());
    let limiter = EffectDevice::new(id!(EffectId(1)), name("Limiter"), false, limiter);
    let opening = ModKind::Env(EnvModule {
        attack_ms: 0.1,
        sustain: 0.5,
        release_ms: 20.0,
        ..EnvModule::default()
    });
    let kit_strip = moved(opening, vec![limiter.expect("settings of the kind")]);
    let kit = Rack::new(KIT, kit_strip, Some(kit()), StripRef::Master, vec![]);
    let racks = vec![lead.expect("a rack"), kit.expect("a rack")];
    let mixer = Mixer::new(Strip::master(), racks, Vec::new()).expect("a mixer");
    let mut flags = LiveFlags::default();
    flags.set_strip_muted(StripRef::Rack(KIT), true);
    let sound = Sound::new(mixer, flags, Arc::from([]), 4, Err);
    let mut score = song(sound.expect("nothing followed"));
    write(&mut score, 0, LEAD, 0.0, &[60, 64]);
    for slot in 0..4 {
        if let Some(within) = within {
            write(&mut score, slot, KIT, within, &[KICK]);
        }
    }
    score.finish().expect("a score")
}

#[test]
fn what_a_modulator_gives_is_read_at_the_same_frames_whatever_notes_fall_beside_it() {
    let heard_with = |within| {
        let mut player = player(freely_moved_lead_beside_a_muted_kit(within));
        player.play(0, None);
        hear(&mut player, steps(3.0), 64)
    };

    let alone = heard_with(None);

    assert!(first_heard(&alone).is_some());
    for within in [0.0, 0.003, 0.31, 0.77] {
        assert!(
            heard_with(Some(within)) == alone,
            "a note {within} into each step"
        );
    }
}

/// A master whose low-pass filter is opened by its envelope on every other step of
/// the transport.
fn master_keeping_time() -> Strip {
    let filter = FilterEffect {
        patch: FilterPatch {
            cutoff_hz: 200.0,
            resonance: 0.3,
            env_amount: 4.0,
            ..FilterPatch::default()
        },
        ..FilterEffect::default()
    };
    let name = |name| MixerName::new(name).expect("a short name");
    let filter = EffectKind::Filter(filter);
    let filter = EffectDevice::new(id!(EffectId(1)), name("Filter"), false, filter);
    let chain = vec![filter.expect("settings of the kind")];
    Strip::new(name("Master"), chain, Vec::new(), Vec::new(), 1.0, 0.0).expect("a strip")
}

/// The groove the master's filter plays: open on every other step.
fn every_other_step() -> Arc<[CompiledFilterPattern]> {
    let mut steps = [0; MAX_FILTER_ENV_STEPS];
    for (step, level) in steps.iter_mut().enumerate() {
        *level = if step % 2 == 0 { 127 } else { 0 };
    }
    Arc::from([CompiledFilterPattern {
        resolution: 16,
        length: 16,
        smooth_attack: false,
        steps,
    }])
}

/// A song in which the lead holds a chord through a master that keeps time, and
/// the kit, which is muted, plays a note so far into the first step.
fn chord_through_a_filter_beside_a_muted_kit(within: f32) -> Score {
    let mut flags = LiveFlags::default();
    flags.set_strip_muted(StripRef::Rack(KIT), true);
    let racks = racks_with(Instrument::of(zone_gone_after(2_000.0)));
    let mixer = Mixer::new(master_keeping_time(), racks, Vec::new());
    let sound = Sound::new(mixer.expect("a mixer"), flags, every_other_step(), 4, Err);
    let sound = sound.expect("nothing followed");
    let mut score = song(sound);
    write(&mut score, 0, LEAD, 0.0, &[48, 55]);
    write(&mut score, 0, KIT, within, &[KICK]);
    write(&mut score, 1, KIT, within, &[KICK]);
    score.finish().expect("a score")
}

#[test]
fn what_keeps_time_keeps_it_whatever_notes_fall_between() {
    let heard_with = |within| {
        let mut player = player(chord_through_a_filter_beside_a_muted_kit(within));
        player.play(0, None);
        hear(&mut player, steps(3.0), 64)
    };

    let plain = heard_with(0.0);

    assert!(first_heard(&plain).is_some());
    for within in [0.003, 0.31, 0.77, 0.997] {
        let heard = heard_with(within);
        let apart = heard.iter().zip(&plain).map(|(a, b)| (a[0] - b[0]).abs());
        let apart = apart.fold(0.0, f32::max);
        assert!(
            apart < 1e-4,
            "{apart} apart with a note {within} into the step"
        );
    }
}

#[test]
fn each_step_lasts_as_long_as_its_tempo_says() {
    let twice = Bpm::clamped(BPM.as_f64() * 2.0);
    let tempo = Tempo::stepped(BPM, vec![BPM, twice, BPM, BPM]);
    let span = Span::Song { end: EndRule::Loop };
    let mut score = Builder::new(span, 4, tempo, sound(racks(), 4), []).expect("a score");
    write(&mut score, 2, LEAD, 0.0, &[60]);
    let mut player = player(score.finish().expect("a score"));
    player.play(0, None);

    assert_starts_at(&hear(&mut player, steps(4.0), 64), steps(1.5));
}

#[test]
fn stopping_leaves_notes_that_waited_unplayed_and_the_transport_where_it_was() {
    let mut player = player(song_with_a_note(1, 0.9));
    player.play(0, None);
    hear(&mut player, steps(1.5), 64);

    player.stop();

    assert!(!player.is_playing());
    assert_eq!(player.position(), 1.0);
    assert_eq!(first_heard(&hear(&mut player, steps(2.0), 64)), None);
}

/// How loud the lead's long note is over the half step after a kick, when the lead's
/// strip ducks under the kicks' lane and the kick is written on `lane`. The kit is
/// muted, so only the lead is heard.
fn lead_after_a_kick(lane: Option<LaneId>) -> f32 {
    let name = |name| MixerName::new(name).expect("a short name");
    let lead = StripRef::Rack(LEAD);
    let duck = Duck::new(id!(DuckId(1)), name("Duck"), KICKS, lead, 1.0, 400.0);
    let racks = racks_with(Instrument::of(zone_gone_after(2_000.0)));
    let mixer = Mixer::new(Strip::master(), racks, vec![duck.expect("a duck")]);
    let mut flags = LiveFlags::default();
    flags.set_strip_muted(StripRef::Rack(KIT), true);
    let sound = Sound::new(mixer.expect("a mixer"), flags, Arc::from([]), 4, Err);
    let sound = sound.expect("nothing followed");
    let span = Span::Song { end: EndRule::Loop };
    let mut score = Builder::new(span, 4, Tempo::steady(BPM), sound, [KICKS]).expect("a score");
    write(&mut score, 0, LEAD, 0.0, &[60]);
    let kick = score.play(
        2,
        KIT,
        lane,
        Start::on_time(Offset::START),
        tones(&[KICK]),
        &[],
    );
    kick.expect("a note the score takes");
    let mut player = player(score.finish().expect("a score"));
    player.play(0, None);
    hear(&mut player, steps(2.0), 64);
    let after = hear(&mut player, steps(0.5), 64);
    after
        .iter()
        .fold(0.0, |loudest, frame| frame[0].abs().max(loudest))
}

#[test]
fn the_mixing_is_told_of_each_note_and_the_lane_it_is_written_on() {
    let ducked = lead_after_a_kick(Some(KICKS));
    let free = lead_after_a_kick(None);

    assert!(free > 0.01, "the lead was heard at {free}");
    assert!(ducked < 0.5 * free, "{ducked} against {free}");
}

/// How far into the third step the kick of the next test falls.
const KICK_WITHIN: f32 = 0.37;

/// Three steps of the lead ringing on from a note at the first, through a master that
/// looks ahead and whose fader an envelope pulls down on every note of the kicks'
/// lane; the kit plays a kick so far into the third step, written on `lane`.
fn lead_through_a_master_moved_by_a_kick(lane: Option<LaneId>) -> Vec<[f32; 2]> {
    let name = |name| MixerName::new(name).expect("a short name");
    let limiter = EffectKind::Limiter(LimiterPatch::default());
    let limiter = EffectDevice::new(id!(EffectId(1)), name("Limiter"), false, limiter);
    let env = ModKind::Env(EnvModule {
        attack_ms: 0.1,
        sustain: 0.5,
        release_ms: 20.0,
        ..EnvModule::default()
    });
    let by = id!(ModulatorId(1));
    let modulator = Modulator::new(by, name("Env"), env, false, Some(KICKS));
    let fader = ModTarget::Strip {
        param: StripParam::Gain,
    };
    let link = ModLink::new(id!(LinkId(1)), by, fader, -0.5).expect("a link");
    let chain = vec![limiter.expect("settings of the kind")];
    let modulators = vec![modulator.expect("a modulator")];
    let master = Strip::new(name("Master"), chain, modulators, vec![link], 1.0, 0.0);
    let racks = racks_with(Instrument::of(zone_gone_after(2_000.0)));
    let mixer = Mixer::new(master.expect("a strip"), racks, Vec::new());
    let sound = Sound::new(
        mixer.expect("a mixer"),
        LiveFlags::default(),
        Arc::from([]),
        4,
        Err,
    );
    let sound = sound.expect("nothing followed");
    let span = Span::Song { end: EndRule::Loop };
    let mut score = Builder::new(span, 4, Tempo::steady(BPM), sound, [KICKS]).expect("a score");
    write(&mut score, 0, LEAD, 0.0, &[60]);
    let within = Offset::new(KICK_WITHIN).expect("a place within a step");
    let kick = score.play(2, KIT, lane, Start::on_time(within), tones(&[KICK]), &[]);
    kick.expect("a note the score takes");
    let mut player = player(score.finish().expect("a score"));
    player.play(0, None);
    hear(&mut player, steps(3.0), 64)
}

#[test]
fn a_note_moves_the_mixing_on_the_frame_its_sound_reaches_what_it_moves() {
    let moved = lead_through_a_master_moved_by_a_kick(Some(KICKS));
    let unmoved = lead_through_a_master_moved_by_a_kick(None);

    let apart = moved
        .iter()
        .zip(&unmoved)
        .position(|(moved, unmoved)| moved != unmoved);
    let apart = apart.expect("a kick on the lane moves the master's fader");
    let reached = steps(2.0 + f64::from(KICK_WITHIN)) + limiter_lookahead_frames(RATE);
    assert!(
        apart.abs_diff(reached) <= 1,
        "moved at {apart}, and the kick's sound reaches the fader at {reached}"
    );
}

/// What is heard over four steps at `bpm` of the lead ringing on from a note at the
/// first step, through a master whose fader an envelope pulls down while a note of the
/// kicks' lane is held; the kit plays a kick on that lane at the second step, held for
/// `gate` steps.
fn lead_under_a_kick_held_for(bpm: Bpm, gate: f32) -> Vec<[f32; 2]> {
    use cadence_music::note::{NoteGate, Tones};
    let name = |name| MixerName::new(name).expect("a short name");
    let env = ModKind::Env(EnvModule {
        attack_ms: 0.1,
        sustain: 0.5,
        release_ms: 20.0,
        ..EnvModule::default()
    });
    let by = id!(ModulatorId(1));
    let modulator = Modulator::new(by, name("Env"), env, false, Some(KICKS));
    let fader = ModTarget::Strip {
        param: StripParam::Gain,
    };
    let link = ModLink::new(id!(LinkId(1)), by, fader, -0.5).expect("a link");
    let modulators = vec![modulator.expect("a modulator")];
    let master = Strip::new(name("Master"), Vec::new(), modulators, vec![link], 1.0, 0.0);
    let racks = racks_with(Instrument::of(zone_gone_after(2_000.0)));
    let mixer = Mixer::new(master.expect("a strip"), racks, Vec::new());
    let sound = Sound::new(
        mixer.expect("a mixer"),
        LiveFlags::default(),
        Arc::from([]),
        4,
        Err,
    );
    let sound = sound.expect("nothing followed");
    let span = Span::Song { end: EndRule::Loop };
    let mut score = Builder::new(span, 4, Tempo::steady(bpm), sound, [KICKS]).expect("a score");
    write(&mut score, 0, LEAD, 0.0, &[60]);
    let gate = NoteGate::new(gate).expect("a gate");
    let kick = Tones::one(cadence_music::note::Tone {
        gate,
        ..tones(&[KICK]).lead()
    });
    let on_time = Start::on_time(Offset::START);
    let kick = score.play(1, KIT, Some(KICKS), on_time, kick, &[]);
    kick.expect("a note the score takes");
    let mut player = player(score.finish().expect("a score"));
    player.play(0, None);
    let frames = (4.0 * bpm.step_seconds() * RATE).round() as usize;
    hear(&mut player, frames, 64)
}

#[test]
fn a_struck_note_is_held_for_the_frames_its_gate_lasts_at_the_tempo_it_is_played() {
    // At 120 beats a minute a step is 6,000 frames at 48 kHz, so a kick at the second
    // step held half a step lets go at frame 9,000; at 90 a step is 8,000 frames, and
    // it lets go at frame 12,000. Until then it is heard as one held to the end.
    for (bpm, let_go) in [(120.0, 9_000), (90.0, 12_000)] {
        let bpm = Bpm::clamped(bpm);
        let held = lead_under_a_kick_held_for(bpm, 0.5);
        let longer = lead_under_a_kick_held_for(bpm, 4.0);
        let apart = held
            .iter()
            .zip(&longer)
            .position(|(one, other)| one != other);
        let apart = apart.expect("a kick let go sooner is heard to be");
        let within = let_go..let_go + AUDIO_SUB_BLOCK_FRAMES;
        assert!(within.contains(&apart), "at {bpm:?} let go at {apart}");
    }
}

#[test]
fn playing_asks_the_heap_for_nothing() {
    let mut player = player(busy_song());
    let mut out = [[0.0; 2]; 1_000];

    assert_no_heap_operations(|| {
        player.play(0, None);
        for _ in 0..40 {
            player.render(&mut out);
        }
        player.stop();
        player.render(&mut out);
        player.play(2, Some(3));
        while player.render_run().is_some() {}
    });
}

#[test]
fn the_transport_plays_the_last_step_it_counts_and_comes_to_rest_there() {
    // A note on every step: each of the last two steps the transport counts plays its own.
    let mut score = song(sound(racks(), 4));
    for slot in 0..4 {
        write(&mut score, slot, LEAD, 0.0, &[60]);
    }
    let score = score.finish().expect("a score");
    let mut player = player(score.clone());
    player.play(u64::MAX - 1, None);
    let heard = hear(&mut player, steps(1.0), 64);
    assert_starts_at(&heard, 0);
    assert!(player.is_playing());
    let heard = hear(&mut player, steps(1.0), 64);
    assert_starts_at(&heard, 0);
    assert!(player.is_playing());
    hear(&mut player, 64, 64);
    assert!(!player.is_playing());
    assert_eq!(player.position(), u64::MAX as f64);

    // Started there, it plays that one step, each run at least a frame of it.
    let mut player = self::player(score.clone());
    player.play(u64::MAX, None);
    let most = steps(2.0);
    let runs = (0..most).take_while(|_| player.render_run().is_some());
    let runs = runs.count();
    assert!(runs > 0 && runs < most && !player.is_playing());
    assert_eq!(player.position(), u64::MAX as f64);

    // Told to stop at it, it plays nothing.
    let mut player = self::player(score);
    player.play(u64::MAX, Some(u64::MAX));
    assert_eq!(player.render_run(), None);
}

#[test]
fn a_rate_below_the_minimum_runs_at_the_minimum_up_to_the_last_step() {
    // A rate below the sanitized minimum (1 kHz) is held to 1 kHz for clock, voices and
    // mixing alike, so at 120 BPM each step lasts 125 frames.
    let mut score = song(sound(racks(), 4));
    write(&mut score, 1, LEAD, 0.5, &[60]);
    let score = score.finish().expect("a score");
    let mut player = Player::new(score, SampleBank::default(), 4.0);
    player.play(u64::MAX - 8, None);
    let runs = (0..2_000).map_while(|_| player.render_run().map(<[_]>::len));
    let frames: usize = runs.sum();
    assert_eq!(frames, 9 * 125);
    assert_eq!(player.position(), u64::MAX as f64);
}

/// A zone that outputs an exact constant stereo DC value (`1 / sqrt(2)` via equal-power
/// center pan) from frame 0 while its note is held: a slow unipolar square LFO (`0.05 Hz`,
/// high at `1.0` for 10 seconds) through a VCA and output at unity.
fn constant_dc_zone() -> cadence_sound::instrument::Zone {
    use crate::modular_voice::fixture::{build_zone, cable, module};
    use cadence_sound::instrument::{InPort, LfoShape, ModuleKind, OutModule, VcaModule};
    let mut zone = build_zone(
        vec![
            module(
                1,
                "Dc",
                ModuleKind::Lfo(LfoModule {
                    shape: LfoShape::Square,
                    rate_hz: 0.05,
                    bipolar: false,
                    retrigger: true,
                    ..LfoModule::default()
                }),
            ),
            module(
                2,
                "Vca",
                ModuleKind::Vca(VcaModule {
                    gain: 1.0,
                    bias: 1.0,
                }),
            ),
            module(
                3,
                "Out",
                ModuleKind::Out(OutModule {
                    gain_db: 0.0,
                    pan: 0.0,
                    spread: 0.0,
                }),
            ),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 3, InPort::In, 1.0),
        ],
    );
    zone.set_voice(zone.playing().voice().with_phase_reset(true));
    zone
}

/// Long gate note on `rack` at `(slot, within)` lasting `gate` steps.
fn write_held(
    score: &mut Builder,
    slot: usize,
    rack: cadence_id::RackId,
    within: f32,
    pitch: i32,
    gate: f32,
    locks: &[cadence_playback::score::Lock],
) {
    use cadence_music::note::{NoteGate, Tone, Tones, Velocity};
    use cadence_notation::note::MidiNote;
    let tone = Tones::one(Tone {
        pitch: MidiNote::nearest(pitch),
        velocity: Velocity::new(1.0).expect("velocity"),
        gate: NoteGate::new(gate).expect("gate"),
    });
    let start = Start::on_time(Offset::new(within).expect("within"));
    score.play(slot, rack, None, start, tone, locks).unwrap();
}

#[test]
fn strip_fader_pan_and_send_ramps_land_exact_with_zero_glide_lag_and_hold_never_anticipates() {
    use cadence_dsp::gain::pan_stereo_balance;
    use cadence_sound::mixer::RackSend;

    const ROOM: cadence_id::RackId = id!(RackId(3));
    let name = |s| MixerName::new(s).expect("name");
    let dc_inst = Instrument::of(constant_dc_zone());
    let send = RackSend::new(ROOM, 0.0).expect("send");
    let room_strip = Strip::new(name("Room"), vec![], vec![], vec![], 1.0, 0.0).expect("strip");
    let room = Rack::new(ROOM, room_strip, None, StripRef::Master, vec![]).expect("room");

    // 1. Triangle Ramp on strip fader [0.0, 1.0, 0.0, 1.0]: exact peak at step boundary,
    //    exact linearity at every follow boundary, zero GLIDE_MS lag, zero corner rounding.
    let fader_target = MixerParam::Strip {
        strip: StripRef::Rack(LEAD),
        param: StripParam::Gain,
    };
    let along_gain = |g: f32| StripParam::Gain.spec().normalize(g);
    let make_player =
        |mode: ValueMode, values: [f32; 4], target: MixerParam, pan_lead: f32| -> Player {
            let lead_strip =
                Strip::new(name("Lead"), vec![], vec![], vec![], 1.0, pan_lead).expect("strip");
            let l = Rack::new(
                LEAD,
                lead_strip,
                Some(dc_inst.clone()),
                StripRef::Master,
                vec![send],
            )
            .expect("lead");
            let mixer = Mixer::new(Strip::master(), vec![l, room.clone()], vec![]).expect("mixer");
            let mut snd =
                Sound::new(mixer, LiveFlags::default(), Arc::from([]), 4, Err).expect("sound");
            snd.drive_mixer(target, Moving::new(mode, values).unwrap())
                .unwrap();
            let mut sc = song(snd);
            write_held(&mut sc, 0, LEAD, 0.0, 60, 4.0, &[]);
            let mut p = player(sc.finish().expect("score"));
            p.play(0, None);
            p
        };

    // Baseline steady unity level from the constant DC zone (equal-power pan center = 1/sqrt(2)).
    let dc_unity = {
        let mut p = make_player(ValueMode::Hold, [along_gain(1.0); 4], fader_target, 0.0);
        hear(&mut p, 128, 64)[64][0]
    };
    assert!((dc_unity - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);

    // Ramp fader 0.0 -> 1.0 across step 0 (6000 frames), then 1.0 -> 0.0 across step 1.
    let mut p_ramp = make_player(
        ValueMode::Ramp,
        [
            along_gain(0.0),
            along_gain(1.0),
            along_gain(0.0),
            along_gain(1.0),
        ],
        fader_target,
        0.0,
    );
    let heard = hear(&mut p_ramp, steps(2.0), 64);
    // At every 64-frame follow boundary within step 0, output matches the exact straight line
    // (a 4 ms GLIDE_MS lag would lag behind by ~192 frames / >3% of full scale!).
    for reading_frame in [64usize, 640, 3_008, 5_952, 6_000] {
        let frac = reading_frame as f32 / 6_000.0;
        let expected_gain = StripParam::Gain
            .spec()
            .denormalize(along_gain(0.0) + (along_gain(1.0) - along_gain(0.0)) * frac);
        let actual = heard[reading_frame - 1][0];
        let expected = dc_unity * expected_gain;
        assert!(
            (actual - expected).abs() < 1e-4,
            "fader ramp at frame {reading_frame}: got {actual}, expected {expected}"
        );
    }
    // Exact peak at step 0->1 boundary (frame 5999) with zero corner rounding!
    assert!(
        (heard[5_999][0] - dc_unity).abs() < 1e-5,
        "peak at step boundary rounded: got {}, expected {dc_unity}",
        heard[5_999][0]
    );
    // And exact trough back to 0.0 at step 1->2 boundary (frame 11999).
    assert!(
        heard[11_999][0].abs() < 1e-5,
        "trough at step 1->2 boundary: got {}",
        heard[11_999][0]
    );

    // 2. Hold fader [0.0, 1.0, 0.0, 1.0]: zero anticipation before step 1, click-free
    //    straight ramp over one follow span (64 frames) starting at frame 6000.
    let mut p_hold = make_player(
        ValueMode::Hold,
        [
            along_gain(0.0),
            along_gain(1.0),
            along_gain(0.0),
            along_gain(1.0),
        ],
        fader_target,
        0.0,
    );
    let held = hear(&mut p_hold, steps(2.0), 64);
    assert!(
        held[..6_000].iter().all(|f| f[0] == 0.0),
        "Hold lane anticipated step 1 before frame 6000"
    );
    // Single-sample step across the 64-frame transition is linear (~dc_unity/64), zero click!
    let max_step = held[5_999..6_070]
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).abs())
        .fold(0.0_f32, f32::max);
    let expected_step = dc_unity / 64.0;
    assert!(
        (max_step - expected_step).abs() < 1e-4,
        "Hold step ramp slope: got {max_step}, expected {expected_step}"
    );
    // Arrives exact at frame 6063 (64 frames into step 1, NOT 192+ frames of GLIDE_MS!).
    assert!(
        (held[6_063][0] - dc_unity).abs() < 1e-5,
        "Hold lane at frame 6063: got {}, expected {dc_unity}",
        held[6_063][0]
    );

    // 3. Ramp on strip pan (-1.0 -> +1.0) lands exact hard-right on frame 5999.
    let pan_target = MixerParam::Strip {
        strip: StripRef::Rack(LEAD),
        param: StripParam::Pan,
    };
    let mut p_pan = make_player(ValueMode::Ramp, [0.0, 1.0, 0.0, 1.0], pan_target, 0.0);
    let panned = hear(&mut p_pan, steps(1.0), 64);
    let [end_l, end_r] = pan_stereo_balance(1.0_f32);
    assert!(
        (panned[5_999][0] - dc_unity * end_l).abs() < 1e-5
            && (panned[5_999][1] - dc_unity * end_r).abs() < 1e-5,
        "pan ramp at frame 5999: got {:?}, expected [{}, {}]",
        panned[5_999],
        dc_unity * end_l,
        dc_unity * end_r
    );

    // 4. Ramp on send (0.0 -> 1.0, lead hard-left so right channel hears send alone)
    //    lands exact at frame 5999.
    let send_target = MixerParam::Send {
        rack: LEAD,
        target: ROOM,
    };
    let mut p_send = make_player(ValueMode::Ramp, [0.0, 1.0, 0.0, 1.0], send_target, -1.0);
    let sent = hear(&mut p_send, steps(1.0), 64);
    assert!(
        (sent[5_999][1] - dc_unity).abs() < 1e-5,
        "send ramp at frame 5999: got {}, expected {dc_unity}",
        sent[5_999][1]
    );
}

#[test]
fn shaping_and_modular_and_insert_ramps_arrive_exact_with_zero_glide_lag() {
    use cadence_dsp::level::db_to_lin;
    use cadence_dsp::osc::Waveform;
    use cadence_dsp::saturate::DrivePatch;
    use cadence_sound::instrument::{
        DriveModule, FilterModule, InPort, ModuleKind, ModuleParam, OutModule, PitchTracking,
        VcaModule, VcoModule,
    };
    use cadence_sound::mixer::EffectParam;

    // 1. Instrument Shaping gain ramp (0 dB -> -12 dB across step 0): exact arrival at frame 5999.
    let dc_inst = Instrument::of(constant_dc_zone());
    let mut snd = sound(racks_with(dc_inst.clone()), 4);
    let along_rack_gain = |db: f32| RackParam::Gain.spec().normalize(db);
    snd.drive(
        LEAD,
        InstrumentParam::Rack {
            param: RackParam::Gain,
        },
        Moving::new(
            ValueMode::Ramp,
            [
                along_rack_gain(0.0),
                along_rack_gain(-12.0),
                along_rack_gain(0.0),
                along_rack_gain(-12.0),
            ],
        )
        .unwrap(),
    )
    .unwrap();
    let mut sc = song(snd);
    write_held(&mut sc, 0, LEAD, 0.0, 60, 2.0, &[]);
    let mut p = player(sc.finish().unwrap());
    p.play(0, None);
    let heard = hear(&mut p, steps(1.0), 64);
    let dc_unity = std::f32::consts::FRAC_1_SQRT_2;
    let expected_end = dc_unity * db_to_lin(-12.0_f32);
    assert!(
        (heard[5_999][0] - expected_end).abs() < 1e-4,
        "Shaping gain ramp at frame 5999: got {}, expected {expected_end}",
        heard[5_999][0]
    );

    // 1b. Instrument Shaping cutoff ramp (200 Hz -> 8000 Hz across step 0): arrives at
    //     exact step boundary with zero 4 ms glide lag.
    let saw_inst = Instrument::of({
        use crate::modular_voice::fixture::{build_zone, cable, module};
        let mut z = build_zone(
            vec![
                module(
                    1,
                    "Saw",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Saw,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 220.0,
                        level: 0.8,
                        ..VcoModule::default()
                    }),
                ),
                module(2, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![cable(1, 1, 2, InPort::In, 1.0)],
        );
        z.set_voice(z.playing().voice().with_phase_reset(true));
        z
    });
    let run_shaping_cutoff = |ramped: bool| {
        let mut snd = sound(racks_with(saw_inst.clone()), 4);
        let spec = RackParam::Cutoff.spec();
        let (c0, c1) = (spec.normalize(200.0), spec.normalize(8_000.0));
        let moving = if ramped {
            Moving::new(ValueMode::Ramp, [c0, c1, c1, c1]).unwrap()
        } else {
            Moving::new(ValueMode::Hold, [c1, c1, c1, c1]).unwrap()
        };
        snd.drive(
            LEAD,
            InstrumentParam::Rack {
                param: RackParam::Cutoff,
            },
            moving,
        )
        .unwrap();
        let mut sc = song(snd);
        write_held(&mut sc, 0, LEAD, 0.0, 60, 2.0, &[]);
        let mut p = player(sc.finish().unwrap());
        p.play(0, None);
        hear(&mut p, steps(1.1), 64)
    };
    let sc_ramped = run_shaping_cutoff(true);
    let sc_steady = run_shaping_cutoff(false);
    let sc_err: f32 = sc_ramped[6_032..6_200]
        .iter()
        .zip(&sc_steady[6_032..6_200])
        .map(|(a, b)| (a[0] - b[0]).abs())
        .fold(0.0, f32::max);
    assert!(
        sc_err < 2e-3,
        "Shaping cutoff ramp lagged past step boundary: max err {sc_err}"
    );

    // 2. ModularVoice VCA gain + VCO level + Filter cutoff + Drive mix ramps arrive exact
    //    at step boundary without 4 ms glide lag.
    let mod_zone = {
        use crate::modular_voice::fixture::{build_zone, cable, module};
        let mut z = build_zone(
            vec![
                module(
                    1,
                    "Vco",
                    ModuleKind::Vco(VcoModule {
                        waveform: Waveform::Saw,
                        pitch_tracking: PitchTracking::Fixed,
                        fixed_hz: 220.0,
                        level: 1.0,
                        ..VcoModule::default()
                    }),
                ),
                module(
                    2,
                    "Flt",
                    ModuleKind::Filter(FilterModule {
                        cutoff_hz: 200.0,
                        resonance: 0.0,
                        ..FilterModule::default()
                    }),
                ),
                module(
                    3,
                    "Drv",
                    ModuleKind::Drive(DriveModule {
                        drive: 0.0,
                        tone_hz: 18_000.0,
                        output_db: 0.0,
                        mix: 0.0,
                        ..DriveModule::default()
                    }),
                ),
                module(
                    4,
                    "Vca",
                    ModuleKind::Vca(VcaModule {
                        gain: 0.2,
                        bias: 1.0,
                    }),
                ),
                module(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                cable(1, 1, 2, InPort::In, 1.0),
                cable(2, 2, 3, InPort::In, 1.0),
                cable(3, 3, 4, InPort::In, 1.0),
                cable(4, 4, 5, InPort::In, 1.0),
            ],
        );
        z.set_voice(z.playing().voice().with_phase_reset(true));
        z
    };
    let inst = Instrument::of(mod_zone);
    let zone_id = inst.first().0;

    // Ramp VCA gain 0.2 -> 1.0, Filter cutoff 200 Hz -> 8000 Hz, VCO level 0.5 -> 1.0,
    // Drive mix 0.0 -> 1.0 across step 0, then hold steady across step 1.
    // Compare early step 1 against a reference already at target from step 0: zero lag!
    let run_mod = |ramped: bool| {
        let mut snd = sound(racks_with(inst.clone()), 4);
        let spec_cutoff = ModuleParam::Cutoff.spec();
        let spec_vca = ModuleParam::VcaGain.spec();
        let spec_level = ModuleParam::Level.spec();
        let (c0, c1) = (spec_cutoff.normalize(200.0), spec_cutoff.normalize(8_000.0));
        let (g0, g1) = (spec_vca.normalize(0.2), spec_vca.normalize(1.0));
        let (l0, l1) = (spec_level.normalize(0.5), spec_level.normalize(1.0));
        let vals = |a: f32, b: f32| {
            if ramped {
                Moving::new(ValueMode::Ramp, [a, b, b, b]).unwrap()
            } else {
                Moving::new(ValueMode::Hold, [b, b, b, b]).unwrap()
            }
        };
        snd.drive(
            LEAD,
            InstrumentParam::Module {
                zone: zone_id,
                module: id!(ModuleId(2)),
                param: ModuleParam::Cutoff,
            },
            vals(c0, c1),
        )
        .unwrap();
        snd.drive(
            LEAD,
            InstrumentParam::Module {
                zone: zone_id,
                module: id!(ModuleId(4)),
                param: ModuleParam::VcaGain,
            },
            vals(g0, g1),
        )
        .unwrap();
        snd.drive(
            LEAD,
            InstrumentParam::Module {
                zone: zone_id,
                module: id!(ModuleId(1)),
                param: ModuleParam::Level,
            },
            vals(l0, l1),
        )
        .unwrap();
        snd.drive(
            LEAD,
            InstrumentParam::Module {
                zone: zone_id,
                module: id!(ModuleId(3)),
                param: ModuleParam::Mix,
            },
            vals(0.0, 1.0),
        )
        .unwrap();
        let mut sc = song(snd);
        write_held(&mut sc, 0, LEAD, 0.0, 60, 2.0, &[]);
        let mut p = player(sc.finish().unwrap());
        p.play(0, None);
        hear(&mut p, steps(1.25), 64)
    };
    let ramped_mod = run_mod(true);
    let steady_mod = run_mod(false);
    // Just 1 ms (48 frames) into step 1 — well before 4 ms GLIDE_MS would settle —
    // the ramped modular voice already matches the settled target voice tightly!
    let err: f32 = ramped_mod[6_048..6_300]
        .iter()
        .zip(&steady_mod[6_048..6_300])
        .map(|(a, b)| (a[0] - b[0]).abs())
        .fold(0.0, f32::max);
    assert!(
        err < 2e-3,
        "ModularVoice ramps lagged past step boundary: max err {err}"
    );

    // 3. Mixer Insert ramps: RhythmicFilter cutoff (200 -> 10000 Hz) + Drive output_db (0 -> +6 dB)
    //    arrive at exact step boundary with zero GLIDE_MS lag.
    let name = |s| MixerName::new(s).expect("name");
    let rf_dev = EffectDevice::new(
        id!(EffectId(1)),
        name("Filter"),
        false,
        EffectKind::Filter(FilterEffect {
            patch: FilterPatch {
                cutoff_hz: 200.0,
                resonance: 0.0,
                mix: 1.0,
                ..FilterPatch::default()
            },
            ..FilterEffect::default()
        }),
    )
    .unwrap();
    let drv_dev = EffectDevice::new(
        id!(EffectId(2)),
        name("Drive"),
        false,
        EffectKind::Drive(DrivePatch {
            drive: 0.0,
            tone_hz: 18_000.0,
            output_db: 0.0,
            mix: 1.0,
            ..DrivePatch::default()
        }),
    )
    .unwrap();
    let run_insert = |ramped: bool| {
        let strip = Strip::new(
            name("Lead"),
            vec![rf_dev.clone(), drv_dev.clone()],
            vec![],
            vec![],
            1.0,
            0.0,
        )
        .unwrap();
        let lead = Rack::new(LEAD, strip, Some(dc_inst.clone()), StripRef::Master, vec![]).unwrap();
        let mixer = Mixer::new(Strip::master(), vec![lead], vec![]).unwrap();
        let mut snd = Sound::new(mixer, LiveFlags::default(), Arc::from([]), 4, Err).unwrap();
        let out_spec = EffectParam::Output.spec();
        let (o0, o1) = (out_spec.normalize(0.0), out_spec.normalize(6.0));
        let fc_spec = EffectParam::Cutoff.spec();
        let (f0, f1) = (fc_spec.normalize(200.0), fc_spec.normalize(10_000.0));
        let mk = |a: f32, b: f32| {
            if ramped {
                Moving::new(ValueMode::Ramp, [a, b, b, b]).unwrap()
            } else {
                Moving::new(ValueMode::Hold, [b, b, b, b]).unwrap()
            }
        };
        snd.drive_mixer(
            MixerParam::Effect {
                device: id!(EffectId(1)),
                param: EffectParam::Cutoff,
            },
            mk(f0, f1),
        )
        .unwrap();
        snd.drive_mixer(
            MixerParam::Effect {
                device: id!(EffectId(2)),
                param: EffectParam::Output,
            },
            mk(o0, o1),
        )
        .unwrap();
        let mut sc = song(snd);
        write_held(&mut sc, 0, LEAD, 0.0, 60, 2.0, &[]);
        let mut p = player(sc.finish().unwrap());
        p.play(0, None);
        hear(&mut p, steps(1.1), 64)
    };
    let ins_ramped = run_insert(true);
    let ins_steady = run_insert(false);
    // At frame 6016 (0.33 ms into step 1), Drive output_db + RhythmicFilter cutoff have
    // already landed exact (zero 4 ms lag!).
    let ins_err: f32 = ins_ramped[6_016..6_200]
        .iter()
        .zip(&ins_steady[6_016..6_200])
        .map(|(a, b)| (a[0] - b[0]).abs())
        .fold(0.0, f32::max);
    assert!(
        ins_err < 1e-3,
        "Insert ramps lagged past step boundary: max err {ins_err}"
    );
}

#[test]
fn mid_interval_note_snaps_at_start_frame_and_ramps_exact_to_interval_end() {
    use cadence_dsp::level::db_to_lin;

    let dc_inst = Instrument::of(constant_dc_zone());
    let along = |db: f32| RackParam::Gain.spec().normalize(db);
    let make = |within: f32| {
        let mut snd = sound(racks_with(dc_inst.clone()), 4);
        snd.drive(
            LEAD,
            InstrumentParam::Rack {
                param: RackParam::Gain,
            },
            Moving::new(
                ValueMode::Ramp,
                [along(-24.0), along(0.0), along(0.0), along(0.0)],
            )
            .unwrap(),
        )
        .unwrap();
        let mut sc = song(snd);
        write_held(&mut sc, 0, LEAD, within, 60, 2.0, &[]);
        let mut p = player(sc.finish().unwrap());
        p.play(0, None);
        hear(&mut p, 128, 64)
    };

    // Frame 18 is `within = 0.003` into a 6000-frame step (midway inside the first 64-frame
    // follow interval). Its voice snaps at frame 18 and ramps over the remaining 46 frames
    // to land exact on frame 63 — matching the note started at frame 0 from frame 63 onward!
    let from_start = make(0.0);
    let mid_interval = make(0.003);
    assert_eq!(mid_interval[17][0], 0.0);
    // First sample at frame 18 is already near v(18/6000) (not stuck at v(0) or 0).
    let expected_18 = std::f32::consts::FRAC_1_SQRT_2
        * db_to_lin(
            RackParam::Gain
                .spec()
                .denormalize(along(-24.0) + (along(0.0) - along(-24.0)) * (18.0 / 6_000.0)),
        );
    assert!(
        (mid_interval[18][0] - expected_18).abs() < 2e-3,
        "mid-interval start at frame 18: got {}, expected {expected_18}",
        mid_interval[18][0]
    );
    // By frame 63 (end of the first follow interval), mid-interval voice has arrived exact!
    for f in 63..128 {
        assert!(
            (mid_interval[f][0] - from_start[f][0]).abs() < 1e-5,
            "frame {f}: mid={} vs from_start={}",
            mid_interval[f][0],
            from_start[f][0]
        );
    }
}

#[test]
fn mono_legato_take_over_preserves_four_ms_glide_on_stationary_params_across_follow_ticks() {
    use cadence_dsp::level::db_to_lin;
    use cadence_playback::score::Lock;
    use cadence_sound::instrument::VoiceMode;

    // Mono legato DC zone: step 0 locks RackParam::Gain to -24 dB, step 1 strikes an
    // unlocked legato note (targeting 0 dB) while a stationary Hold lane also sits on
    // RackParam::Gain at 0 dB (and another lane actively ramps RackParam::Pan).
    let mut zone = constant_dc_zone();
    zone.set_voice(
        zone.playing()
            .voice()
            .with_voice_mode(VoiceMode::Mono)
            .with_legato(true),
    );
    let inst = Instrument::of(zone);
    let along_gain = |db: f32| RackParam::Gain.spec().normalize(db);

    let mut snd = sound(racks_with(inst), 4);
    snd.drive(
        LEAD,
        InstrumentParam::Rack {
            param: RackParam::Gain,
        },
        Moving::new(ValueMode::Hold, [along_gain(0.0); 4]).unwrap(),
    )
    .unwrap();
    snd.drive(
        LEAD,
        InstrumentParam::Rack {
            param: RackParam::Pan,
        },
        Moving::new(ValueMode::Ramp, [0.5, 0.5, 0.5, 0.5]).unwrap(),
    )
    .unwrap();
    let mut sc = song(snd);
    let lock_low = Lock::new(
        InstrumentParam::Rack {
            param: RackParam::Gain,
        }
        .into(),
        along_gain(-24.0),
    );
    write_held(&mut sc, 0, LEAD, 0.0, 60, 2.0, &[lock_low]);
    write_held(&mut sc, 1, LEAD, 0.0, 62, 2.0, &[]);

    let mut p = player(sc.finish().unwrap());
    p.play(0, None);
    let heard = hear(&mut p, steps(1.2), 64);

    let dc_unity = std::f32::consts::FRAC_1_SQRT_2;
    let low = dc_unity * db_to_lin(-24.0_f32);
    // Just before step 1, still at locked -24 dB.
    assert!((heard[5_999][0] - low).abs() < 1e-4);

    // After 64 frames (1 follow tick, 1.33 ms): if the follow tick had cut the legato glide
    // short with Pace::Ramp(64), level would already be 100% (dc_unity). Instead it stays on
    // the 4 ms one-pole glide (~28.3% of the way: 1 - exp(-64/192)).
    let frac_64 = (heard[6_063][0] - low) / (dc_unity - low);
    let expected_64 = 1.0 - (-64.0_f32 / 192.0).exp();
    assert!(
        (frac_64 - expected_64).abs() < 0.02,
        "legato glide at 64 frames cut short: frac={frac_64}, expected {expected_64}"
    );

    // After 192 frames (4 ms, 3 follow ticks): reaches 1 - 1/e ~= 63.2%!
    let frac_192 = (heard[6_191][0] - low) / (dc_unity - low);
    let expected_192 = 1.0 - (-1.0_f32).exp();
    assert!(
        (frac_192 - expected_192).abs() < 0.02,
        "legato glide at 192 frames (4 ms): frac={frac_192}, expected {expected_192}"
    );
}

#[test]
fn ramped_voice_modular_and_mixer_rendering_performs_no_heap_operations() {
    use cadence_dsp::saturate::DrivePatch;
    use cadence_sound::instrument::ModuleParam;
    use cadence_sound::mixer::EffectParam;

    let name = |s| MixerName::new(s).expect("name");
    let rf = EffectDevice::new(
        id!(EffectId(1)),
        name("Filter"),
        false,
        EffectKind::Filter(FilterEffect::default()),
    )
    .unwrap();
    let drv = EffectDevice::new(
        id!(EffectId(2)),
        name("Drive"),
        false,
        EffectKind::Drive(DrivePatch::default()),
    )
    .unwrap();
    let mut zone = constant_dc_zone();
    zone.set_voice(
        zone.playing()
            .voice()
            .with_voice_mode(cadence_sound::instrument::VoiceMode::Mono)
            .with_legato(true),
    );
    let inst = Instrument::of(zone);
    let zone_id = inst.first().0;
    let strip = Strip::new(name("Lead"), vec![rf, drv], vec![], vec![], 1.0, 0.0).unwrap();
    let lead = Rack::new(LEAD, strip, Some(inst), StripRef::Master, vec![]).unwrap();
    let mixer = Mixer::new(Strip::master(), vec![lead], vec![]).unwrap();
    let mut snd = Sound::new(mixer, LiveFlags::default(), Arc::from([]), 4, Err).unwrap();

    snd.drive(
        LEAD,
        InstrumentParam::Rack {
            param: RackParam::Cutoff,
        },
        Moving::new(ValueMode::Ramp, [0.2, 0.9, 0.3, 0.8]).unwrap(),
    )
    .unwrap();
    snd.drive(
        LEAD,
        InstrumentParam::Module {
            zone: zone_id,
            module: id!(ModuleId(2)),
            param: ModuleParam::VcaGain,
        },
        Moving::new(ValueMode::Ramp, [0.3, 1.0, 0.4, 0.9]).unwrap(),
    )
    .unwrap();
    snd.drive(
        LEAD,
        InstrumentParam::Cable {
            zone: zone_id,
            cable: id!(CableId(1)),
        },
        Moving::new(ValueMode::Ramp, [0.5, 1.0, 0.5, 1.0]).unwrap(),
    )
    .unwrap();
    snd.drive_mixer(
        MixerParam::Strip {
            strip: StripRef::Rack(LEAD),
            param: StripParam::Gain,
        },
        Moving::new(ValueMode::Ramp, [0.2, 1.0, 0.4, 0.8]).unwrap(),
    )
    .unwrap();
    snd.drive_mixer(
        MixerParam::Effect {
            device: id!(EffectId(1)),
            param: EffectParam::Cutoff,
        },
        Moving::new(ValueMode::Ramp, [0.1, 0.9, 0.2, 0.8]).unwrap(),
    )
    .unwrap();
    snd.drive_mixer(
        MixerParam::Effect {
            device: id!(EffectId(2)),
            param: EffectParam::Drive,
        },
        Moving::new(ValueMode::Hold, [0.1, 0.8, 0.2, 0.9]).unwrap(),
    )
    .unwrap();

    let mut sc = song(snd);
    write_held(&mut sc, 0, LEAD, 0.0, 60, 1.5, &[]);
    write_held(&mut sc, 1, LEAD, 0.25, 64, 1.5, &[]);
    write_held(&mut sc, 2, LEAD, 0.0, 67, 1.5, &[]);
    let mut p = player(sc.finish().unwrap());
    let mut out = [[0.0; 2]; 512];

    assert_no_heap_operations(|| {
        p.play(0, None);
        for _ in 0..48 {
            p.render(&mut out);
        }
        p.stop();
        p.render(&mut out);
    });
    assert!(out.iter().all(|f| f[0].is_finite() && f[1].is_finite()));
}

#[test]
fn asleep_master_pan_and_rack_fader_ramps_advance_at_exact_rate_before_mid_interval_note() {
    use cadence_dsp::gain::pan_stereo_balance;

    let name = |s| MixerName::new(s).expect("name");
    let dc_inst = Instrument::of(constant_dc_zone());
    let dc_unity = std::f32::consts::FRAC_1_SQRT_2;

    // 1. Automated Master Pan (-1.0 -> +1.0 Ramp across step 0), note strikes at frame 32
    //    (halfway through the first 64-frame interval while Master was asleep).
    let lead_strip = Strip::new(name("Lead"), vec![], vec![], vec![], 1.0, 0.0).unwrap();
    let lead = Rack::new(
        LEAD,
        lead_strip,
        Some(dc_inst.clone()),
        StripRef::Master,
        vec![],
    )
    .unwrap();
    let mixer = Mixer::new(Strip::master(), vec![lead], vec![]).unwrap();
    let mut snd = Sound::new(mixer, LiveFlags::default(), Arc::from([]), 4, Err).unwrap();
    snd.drive_mixer(
        MixerParam::Strip {
            strip: StripRef::Master,
            param: StripParam::Pan,
        },
        Moving::new(ValueMode::Ramp, [0.0, 1.0, 0.0, 1.0]).unwrap(),
    )
    .unwrap();
    let mut sc = song(snd);
    // Step 0 at 120 BPM = 6000 frames; 32/6000 lands on exact frame 32.
    write_held(&mut sc, 0, LEAD, 32.0 / 6_000.0, 60, 2.0, &[]);
    let mut p = player(sc.finish().unwrap());
    p.play(0, None);
    let heard = hear(&mut p, 64, 64);

    // Master Pan ramped from -1.0 at frame 0 to pan(64/6000) over 64 frames.
    // On frame 32 (the 33rd sample stepped, index 32), pan must sit at 33/64 of the interval,
    // NOT 64/64 (double-advanced while asleep) and NOT snapped to frame 64.
    let end_pan = -1.0 + 2.0 * (64.0 / 6_000.0);
    let pan_at_32 = -1.0 + (end_pan - (-1.0)) * (33.0 / 64.0);
    let [exp_l, exp_r] = pan_stereo_balance(pan_at_32);
    let actual_r = heard[32][1];
    assert!(
        (actual_r - dc_unity * exp_r).abs() < 1e-4
            && (heard[32][0] - dc_unity * exp_l).abs() < 1e-4,
        "Master Pan at frame 32 double-advanced or snapped: got {:?}, expected [{}, {}]",
        heard[32],
        dc_unity * exp_l,
        dc_unity * exp_r
    );

    // 2. Asleep rack strip fader ramp (0.0 -> 1.0) with note starting at frame 32 must
    //    reflect exact frame-32 progress, not land() at frame 64.
    let lead_strip2 = Strip::new(name("Lead"), vec![], vec![], vec![], 1.0, 0.0).unwrap();
    let lead2 = Rack::new(LEAD, lead_strip2, Some(dc_inst), StripRef::Master, vec![]).unwrap();
    let mixer2 = Mixer::new(Strip::master(), vec![lead2], vec![]).unwrap();
    let mut snd2 = Sound::new(mixer2, LiveFlags::default(), Arc::from([]), 4, Err).unwrap();
    let along_gain = |g: f32| StripParam::Gain.spec().normalize(g);
    snd2.drive_mixer(
        MixerParam::Strip {
            strip: StripRef::Rack(LEAD),
            param: StripParam::Gain,
        },
        Moving::new(
            ValueMode::Ramp,
            [
                along_gain(0.0),
                along_gain(1.0),
                along_gain(0.0),
                along_gain(1.0),
            ],
        )
        .unwrap(),
    )
    .unwrap();
    let mut sc2 = song(snd2);
    write_held(&mut sc2, 0, LEAD, 32.0 / 6_000.0, 60, 2.0, &[]);
    let mut p2 = player(sc2.finish().unwrap());
    p2.play(0, None);
    let heard2 = hear(&mut p2, 64, 64);

    let gain_end = StripParam::Gain
        .spec()
        .denormalize(along_gain(0.0) + (along_gain(1.0) - along_gain(0.0)) * (64.0 / 6_000.0));
    let gain_at_32 = gain_end * (33.0 / 64.0);
    assert!(
        (heard2[32][0] - dc_unity * gain_at_32).abs() < 1e-4,
        "Asleep rack fader ramp at frame 32: got {}, expected {} (end={})",
        heard2[32][0],
        dc_unity * gain_at_32,
        dc_unity * gain_end
    );
}

#[test]
fn strip_modulators_stay_click_free_across_one_frame_step_end_tails() {
    use cadence_dsp::saturate::DrivePatch;
    use cadence_sound::instrument::LfoShape;
    use cadence_sound::mixer::EffectParam;

    // 720_000 / 6401 BPM produces exactly 6401 frames per step at 48 kHz (6401 % 64 == 1),
    // exercising 1-frame step-end follow spans at frames 6400, 12801, 19202, ...
    let bpm = Bpm::clamped(720_000.0 / 6_401.0);
    let name = |s| MixerName::new(s).expect("name");
    let mut mono_dc = constant_dc_zone();
    mono_dc.set_voice(
        mono_dc
            .playing()
            .voice()
            .with_voice_mode(cadence_sound::instrument::VoiceMode::Mono)
            .with_legato(true),
    );
    let dc_inst = Instrument::of(mono_dc);

    let render_mod_on_gain = |mod_kind: ModKind, strike_at_tail: bool| -> Vec<[f32; 2]> {
        let mod_id = id!(ModulatorId(1));
        let modulator = Modulator::new(mod_id, name("Mod"), mod_kind, false, None).unwrap();
        let link = ModLink::new(
            id!(LinkId(1)),
            mod_id,
            ModTarget::Strip {
                param: StripParam::Gain,
            },
            1.0,
        )
        .unwrap();
        let lead_strip =
            Strip::new(name("Lead"), vec![], vec![modulator], vec![link], 0.5, 0.0).unwrap();
        let lead = Rack::new(
            LEAD,
            lead_strip,
            Some(dc_inst.clone()),
            StripRef::Master,
            vec![],
        )
        .unwrap();
        let mixer = Mixer::new(Strip::master(), vec![lead], vec![]).unwrap();
        let snd = Sound::new(mixer, LiveFlags::default(), Arc::from([]), 4, Err).unwrap();
        let mut sc = Builder::new(
            Span::Song { end: EndRule::Stop },
            4,
            Tempo::steady(bpm),
            snd,
            [],
        )
        .unwrap();
        write_held(&mut sc, 0, LEAD, 0.0, 60, 4.0, &[]);
        if strike_at_tail {
            write_held(&mut sc, 0, LEAD, 6_400.0 / 6_401.0, 64, 1.0, &[]);
        }
        let mut p = player(sc.finish().unwrap());
        p.play(0, None);
        hear(&mut p, 22_000, 64)
    };

    // 1. 10 Hz free-running sine LFO: no spike at step-end 1-frame tails.
    let lfo_out = render_mod_on_gain(
        ModKind::Lfo(LfoModule {
            shape: LfoShape::Sine,
            rate_hz: 10.0,
            sync: false,
            retrigger: false,
            bipolar: true,
            ..LfoModule::default()
        }),
        false,
    );
    let lfo_max_step = lfo_out[64..20_000]
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        lfo_max_step < 0.005,
        "10 Hz sine LFO clicked on 1-frame step-end tail: max derivative = {lfo_max_step}"
    );

    // 2. 15 Hz Sample-and-Hold LFO: full-scale S&H jumps must glide smoothly (no single-sample click).
    let sh_out = render_mod_on_gain(
        ModKind::Lfo(LfoModule {
            shape: LfoShape::SampleHold,
            rate_hz: 15.0,
            sync: false,
            retrigger: false,
            bipolar: true,
            ..LfoModule::default()
        }),
        false,
    );
    let sh_max_step = sh_out[64..22_000]
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        sh_max_step < 0.02,
        "15 Hz S&H LFO produced a single-sample click on step-end tail: max derivative = {sh_max_step}"
    );

    // 3. Fast 0.1 ms Envelope struck right on the 1-frame step-end tail (frame 6400).
    let env_out = render_mod_on_gain(
        ModKind::Env(EnvModule {
            attack_ms: 0.1,
            decay_ms: 50.0,
            sustain: 0.0,
            release_ms: 20.0,
            ..EnvModule::default()
        }),
        true,
    );
    let env_tail_step = env_out[6_390..6_420]
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        env_tail_step < 0.015,
        "Fast Env struck at frame 6400 clicked: max derivative = {env_tail_step}"
    );

    // 4. Strip S&H modulator targeting an Insert effect parameter (Drive output_db) stays click-free.
    let mod_id = id!(ModulatorId(1));
    let fx_id = id!(EffectId(1));
    let drv = EffectDevice::new(
        fx_id,
        name("Drive"),
        false,
        EffectKind::Drive(DrivePatch {
            drive: 0.0,
            tone_hz: 18_000.0,
            output_db: 0.0,
            mix: 1.0,
            block_dc: false,
            ..DrivePatch::default()
        }),
    )
    .unwrap();
    let modulator = Modulator::new(
        mod_id,
        name("SH"),
        ModKind::Lfo(LfoModule {
            shape: LfoShape::SampleHold,
            rate_hz: 15.0,
            sync: false,
            retrigger: false,
            bipolar: true,
            ..LfoModule::default()
        }),
        false,
        None,
    )
    .unwrap();
    let link = ModLink::new(
        id!(LinkId(1)),
        mod_id,
        ModTarget::Effect {
            device: fx_id,
            param: EffectParam::Output,
        },
        0.5,
    )
    .unwrap();
    let strip = Strip::new(
        name("Lead"),
        vec![drv],
        vec![modulator],
        vec![link],
        0.5,
        0.0,
    )
    .unwrap();
    let lead = Rack::new(LEAD, strip, Some(dc_inst), StripRef::Master, vec![]).unwrap();
    let mixer = Mixer::new(Strip::master(), vec![lead], vec![]).unwrap();
    let snd = Sound::new(mixer, LiveFlags::default(), Arc::from([]), 4, Err).unwrap();
    let mut sc = Builder::new(
        Span::Song { end: EndRule::Stop },
        4,
        Tempo::steady(bpm),
        snd,
        [],
    )
    .unwrap();
    write_held(&mut sc, 0, LEAD, 0.0, 60, 4.0, &[]);
    let mut p = player(sc.finish().unwrap());
    p.play(0, None);
    let fx_out = hear(&mut p, 22_000, 64);
    let fx_max_step = fx_out[64..22_000]
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        fx_max_step < 0.04,
        "S&H modulator on Drive insert clicked on step-end tail: max derivative = {fx_max_step}"
    );
}

#[test]
fn mid_interval_mono_take_over_continues_unlocked_ramps_and_glides_unlocked_locks() {
    use cadence_dsp::level::db_to_lin;
    use cadence_playback::score::Lock;
    use cadence_sound::control::Control;
    use cadence_sound::instrument::VoiceMode;

    let bpm = Bpm::clamped(300.0); // 2400 frames per step at 48 kHz
    let dc_unity = std::f32::consts::FRAC_1_SQRT_2;
    let spec = RackParam::Gain.spec();

    // Part A: Mid-interval mono take-over (both legato=true and legato=false) continues an
    // unlocked Ramp lane without freezing flat for the remainder of the 64-frame interval.
    for legato in [true, false] {
        let mut zone = constant_dc_zone();
        zone.set_voice(
            zone.playing()
                .voice()
                .with_voice_mode(VoiceMode::Mono)
                .with_legato(legato),
        );
        let mut snd = sound(racks_with(Instrument::of(zone)), 4);
        snd.drive(
            LEAD,
            InstrumentParam::Rack {
                param: RackParam::Gain,
            },
            Moving::new(
                ValueMode::Ramp,
                [
                    spec.normalize(-24.0),
                    spec.normalize(0.0),
                    spec.normalize(0.0),
                    spec.normalize(0.0),
                ],
            )
            .unwrap(),
        )
        .unwrap();
        let mut sc = Builder::new(
            Span::Song { end: EndRule::Stop },
            4,
            Tempo::steady(bpm),
            snd,
            [],
        )
        .unwrap();
        write_held(&mut sc, 0, LEAD, 0.0, 60, 2.0, &[]);
        // Note 2 strikes at exact frame 18 inside the first 64-frame follow interval.
        write_held(&mut sc, 0, LEAD, 18.0 / 2_400.0, 64, 2.0, &[]);
        let mut p = player(sc.finish().unwrap());
        p.play(0, None);
        let heard = hear(&mut p, 64, 64);

        let end_db = spec.denormalize(
            spec.normalize(-24.0)
                + (spec.normalize(0.0) - spec.normalize(-24.0)) * (64.0 / 2_400.0),
        );
        let expected_63 = dc_unity * db_to_lin(end_db);
        assert!(
            (heard[63][0] - expected_63).abs() < 1e-4,
            "mono take_over (legato={legato}) froze ramp at frame 18: frame63={}, expected={expected_63} (frame18={})",
            heard[63][0],
            heard[18][0]
        );
    }

    // Part B: Note 1 locks RackParam::Gain to -24 dB while a Ramp lane sits near 0 dB;
    // Note 2 (unlocked) takes over at frame 63 (remaining = 1 frame). Unlocking the p-lock
    // must glide over GLIDE_MS rather than snapping ~18 dB in 1 sample.
    let mut zone = constant_dc_zone();
    zone.set_voice(
        zone.playing()
            .voice()
            .with_voice_mode(VoiceMode::Mono)
            .with_legato(true),
    );
    let mut snd = sound(racks_with(Instrument::of(zone)), 4);
    snd.drive(
        LEAD,
        InstrumentParam::Rack {
            param: RackParam::Gain,
        },
        Moving::new(
            ValueMode::Ramp,
            [
                spec.normalize(-6.0),
                spec.normalize(0.0),
                spec.normalize(0.0),
                spec.normalize(0.0),
            ],
        )
        .unwrap(),
    )
    .unwrap();
    let mut sc = Builder::new(
        Span::Song { end: EndRule::Stop },
        4,
        Tempo::steady(bpm),
        snd,
        [],
    )
    .unwrap();
    let lock_low = Lock::new(
        Control::Param(InstrumentParam::Rack {
            param: RackParam::Gain,
        }),
        spec.normalize(-24.0),
    );
    write_held(&mut sc, 0, LEAD, 0.0, 60, 2.0, &[lock_low]);
    write_held(&mut sc, 0, LEAD, 63.0 / 2_400.0, 64, 2.0, &[]);
    let mut p = player(sc.finish().unwrap());
    p.play(0, None);
    let heard = hear(&mut p, 80, 64);
    let jump_at_63 = (heard[63][0] - heard[62][0]).abs();
    assert!(
        jump_at_63 < 0.02,
        "unlocking p-lock on mono take_over with remaining=1 snapped in 1 sample: jump={jump_at_63} ({} -> {})",
        heard[62][0],
        heard[63][0]
    );
}

#[test]
fn stopping_or_seeking_mid_interval_clears_stale_ramp_state() {
    let dc_unity = std::f32::consts::FRAC_1_SQRT_2;
    let fader_target = MixerParam::Strip {
        strip: StripRef::Rack(LEAD),
        param: StripParam::Gain,
    };
    let along_gain = |g: f32| StripParam::Gain.spec().normalize(g);
    // Late note at frame 20 cuts the first 64-frame follow interval into a 20-frame run;
    // mono legato keeps a single steady DC carrier across both notes.
    let mut mono_dc = constant_dc_zone();
    mono_dc.set_voice(
        mono_dc
            .playing()
            .voice()
            .with_voice_mode(cadence_sound::instrument::VoiceMode::Mono)
            .with_legato(true),
    );
    let mut snd = sound(racks_with(Instrument::of(mono_dc)), 4);
    snd.drive_mixer(
        fader_target,
        Moving::new(
            ValueMode::Ramp,
            [
                along_gain(0.2),
                along_gain(0.4),
                along_gain(0.8),
                along_gain(1.0),
            ],
        )
        .unwrap(),
    )
    .unwrap();
    let mut sc = song(snd);
    write_held(&mut sc, 0, LEAD, 0.0, 60, 4.0, &[]);
    write_held(&mut sc, 0, LEAD, 20.0 / 6_000.0, 64, 4.0, &[]);
    write_held(&mut sc, 2, LEAD, 0.0, 60, 2.0, &[]);

    let score = sc.finish().unwrap();
    let mut p = player(score.clone());
    p.play(0, None);
    // Render exactly the first 20 frames (leaving follow_in = Some(44) before stopping).
    let _ = hear(&mut p, 20, 20);
    p.stop();
    let after_stop = hear(&mut p, 128, 64);
    // Stopped at step 0: level glides smoothly back to stationary step-0 value (0.2),
    // never continuing the old ramp toward step 1.
    assert!(
        after_stop[127][0] < dc_unity * 0.25,
        "stopped player kept advancing stale ramp: {}",
        after_stop[127][0]
    );

    // Seeking directly with play(2, None) from a mid-interval split starts exact on step 2's
    // fresh 64-frame ramp without keeping a stale 44-frame interval.
    let mut p_seek = player(score);
    p_seek.play(0, None);
    let _ = hear(&mut p_seek, 20, 20);
    p_seek.play(2, None);
    let after_seek = hear(&mut p_seek, 128, 64);
    let expected_step2_end = dc_unity
        * StripParam::Gain
            .spec()
            .denormalize(along_gain(0.8) + (along_gain(1.0) - along_gain(0.8)) * (64.0 / 6_000.0));
    assert!(
        (after_seek[63][0] - expected_step2_end).abs() < 2e-3,
        "play(2, None) after mid-interval split did not start a fresh 64-frame ramp: got {}, expected {expected_step2_end}",
        after_seek[63][0]
    );
}

#[test]
fn player_sanitizes_sample_rate_once_for_clock_voices_and_mixing() {
    let score = song_with_a_note(1, 0.0);
    for (given, expected_rate) in [(f64::NAN, 48_000.0), (0.0, 1_000.0), (1e9, 384_000.0)] {
        let mut from_given = Player::new(score.clone(), SampleBank::default(), given);
        let mut from_expected = Player::new(score.clone(), SampleBank::default(), expected_rate);
        from_given.play(0, None);
        from_expected.play(0, None);
        let frames = (2.0 * BPM.step_seconds() * expected_rate).round() as usize;
        let a = hear(&mut from_given, frames.min(20_000), 64);
        let b = hear(&mut from_expected, frames.min(20_000), 64);
        assert_eq!(a, b, "given rate {given} must match {expected_rate}");
    }
}
