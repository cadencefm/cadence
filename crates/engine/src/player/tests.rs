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
fn a_step_of_a_frame_begins_on_each_frame() {
    // At this rate a step is less than a frame, so it lasts one.
    let mut score = song(sound(racks(), 4));
    write(&mut score, 1, LEAD, 0.5, &[60]);
    let score = score.finish().expect("a score");
    let mut player = Player::new(score, SampleBank::default(), 4.0);
    player.play(u64::MAX - 8, None);
    // Each run is a frame at the least, so the nine steps are over within sixty-four.
    let runs = (0..64).map_while(|_| player.render_run().map(<[_]>::len));
    let frames: usize = runs.sum();
    assert_eq!(frames, 9);
    assert_eq!(player.position(), u64::MAX as f64);
}
