use super::*;
use crate::score::{Builder, Span, Tempo};
use crate::sound::Sound;
use cadence_dsp::sampler_voice::SampleFrames;
use cadence_dsp::tempo::Bpm;
use cadence_id::{ModuleId, ZoneId};
use cadence_sound::mixer::{LiveFlags, Mixer, Strip};
use cadence_sound::sample::{ModuleSampleKey, SampleData, SampleMetadata};
use std::hint::spin_loop;
use std::sync::Mutex;
use std::thread::{self, ThreadId};

/// A score of one step that says `tag` by the transport step its window starts at.
fn score(tag: u64) -> Score {
    let mixer = Mixer::new(Strip::master(), Vec::new(), Vec::new()).unwrap();
    let sound =
        Sound::new(mixer, LiveFlags::default(), Arc::from([]), 1, Err).expect("nothing followed");
    let tempo = Tempo::steady(Bpm::new(120.0).unwrap());
    let span = Span::Live {
        from: tag,
        stop_at: None,
    };
    Builder::new(span, 1, tempo, sound, [])
        .unwrap()
        .finish()
        .unwrap()
}

fn score_tag(score: &Score) -> u64 {
    match score.span() {
        Span::Live { from, .. } => from,
        Span::Song { .. } => panic!("a score made here is a window"),
    }
}

/// Samples that say `tag` by the rack whose sampler plays them.
fn samples(tag: u64, sample: &Arc<SampleData>) -> SampleBank {
    let key = ModuleSampleKey {
        rack: RackId::new(tag).unwrap(),
        zone: ZoneId::new(1).unwrap(),
        module: ModuleId::new(1).unwrap(),
    };
    [(key, Arc::clone(sample))].into()
}

fn samples_tag(samples: &SampleBank) -> u64 {
    samples.iter().next().map_or(0, |(key, _)| key.rack.get())
}

fn a_sample() -> Arc<SampleData> {
    let audio = SampleFrames::new(48_000, vec![0.25; 16].into_boxed_slice(), None).unwrap();
    Arc::new(SampleData::new(audio, SampleMetadata::default()).unwrap())
}

fn key_down(note: i32) -> Command {
    Command::KeyDown {
        rack: RackId::new(1).unwrap(),
        note: MidiNote::nearest(note),
        velocity: Velocity::DEFAULT,
    }
}

fn control(count: usize) -> ControllerEvent {
    let byte = |byte: usize| U7::new((byte % 128) as u8).unwrap();
    ControllerEvent::Control {
        number: byte(count / 128),
        value: byte(count),
    }
}

fn count(event: ControllerEvent) -> usize {
    match event {
        ControllerEvent::Control { number, value } => {
            usize::from(number.get()) * 128 + usize::from(value.get())
        }
        other => panic!("only controls are sent here, not {other:?}"),
    }
}

#[test]
fn every_far_end_can_go_to_the_thread_that_uses_it() {
    fn sendable<T: Send>() {}
    sendable::<ScoreSource>();
    sendable::<CommandSource>();
    sendable::<TelemetrySink>();
    sendable::<ControllerSink>();
    sendable::<Far>();
    sendable::<Near>();
}

#[test]
fn commands_arrive_in_the_order_they_were_sent() {
    let (mut near, mut far) = open();
    let sent = [
        key_down(60),
        Command::Play,
        Command::Seek(32),
        Command::KeyUp {
            rack: RackId::new(1).unwrap(),
            note: MidiNote::nearest(60),
        },
        Command::Silence,
        Command::Stop,
    ];
    for command in sent {
        near.commands.send(command).unwrap();
    }
    let received: Vec<_> = std::iter::from_fn(|| far.commands.receive()).collect();
    assert_eq!(received, sent);
    assert_eq!(far.commands.receive(), None);
}

#[test]
fn a_full_queue_gives_the_command_back() {
    let (mut near, mut far) = open();
    for step in 0..1024 {
        near.commands.send(Command::Seek(step)).unwrap();
    }
    // The 1025th has no room, and comes back whole.
    assert_eq!(
        near.commands.send(Command::Seek(1024)),
        Err(Full(Command::Seek(1024)))
    );
    assert_eq!(far.commands.receive(), Some(Command::Seek(0)));
    // One taken makes room for one.
    near.commands.send(Command::Seek(1024)).unwrap();
    assert_eq!(
        near.commands.send(Command::Seek(1025)),
        Err(Full(Command::Seek(1025)))
    );
    let received: Vec<_> = std::iter::from_fn(|| far.commands.receive()).collect();
    let steps: Vec<_> = (1..=1024).map(Command::Seek).collect();
    assert_eq!(received, steps);
}

#[test]
fn the_newest_score_and_samples_are_taken_up_and_one_not_taken_up_is_replaced() {
    let (mut near, mut far) = open();
    let sample = a_sample();
    let (mut score, mut held) = (None, SampleBank::default());
    // Nothing is held before anything is published.
    assert_eq!(
        far.scores.take_up(&mut score, &mut held),
        TakenUp::default()
    );
    assert!(score.is_none() && held.is_empty());

    near.scores.load(samples(1, &sample));
    near.scores.load(samples(2, &sample));
    near.scores.publish(self::score(1));
    near.scores.publish(self::score(2));
    let taken = far.scores.take_up(&mut score, &mut held);
    assert_eq!(
        taken,
        TakenUp {
            score: true,
            samples: true
        }
    );
    assert_eq!(score.as_ref().map(score_tag), Some(2));
    assert_eq!(samples_tag(&held), 2);

    // Nothing newer: nothing changes.
    let taken = far.scores.take_up(&mut score, &mut held);
    assert_eq!(taken, TakenUp::default());
    assert_eq!(score.as_ref().map(score_tag), Some(2));

    // Samples loaded for a score not yet published are taken up with the one playing.
    near.scores.load(samples(3, &sample));
    let taken = far.scores.take_up(&mut score, &mut held);
    assert_eq!(
        taken,
        TakenUp {
            score: false,
            samples: true
        }
    );
    assert_eq!(score.as_ref().map(score_tag), Some(2));
    assert_eq!(samples_tag(&held), 3);
    near.scores.publish(self::score(3));
    let taken = far.scores.take_up(&mut score, &mut held);
    assert_eq!(
        taken,
        TakenUp {
            score: true,
            samples: false
        }
    );
    assert_eq!(score.as_ref().map(score_tag), Some(3));
}

#[test]
fn the_latest_account_is_given_once() {
    let (mut near, mut far) = open();
    assert_eq!(near.telemetry.latest(), None);
    let at = |step| Telemetry {
        transport: Transport {
            playing: true,
            step,
        },
    };
    far.telemetry.publish(at(1));
    far.telemetry.publish(at(2));
    assert_eq!(near.telemetry.latest(), Some(at(2)));
    assert_eq!(near.telemetry.latest(), None);
    far.telemetry.publish(at(3));
    assert_eq!(near.telemetry.latest(), Some(at(3)));
    assert_eq!(near.telemetry.latest(), None);
}

#[test]
fn controller_messages_past_a_full_queue_are_counted_and_not_sent() {
    let (mut near, mut far) = open();
    for sent in 0..4096 + 3 {
        far.controllers.send(control(sent));
    }
    let drained = near.controllers.drain();
    // The first 4096 arrive, oldest first; the three after them are lost.
    let counts: Vec<_> = drained.into_iter().map(count).collect();
    assert_eq!(counts, (0..4096).collect::<Vec<_>>());
    assert_eq!(near.controllers.lost(), 3);
    assert_eq!(near.controllers.drain(), []);
    far.controllers.send(control(9));
    assert_eq!(near.controllers.drain(), [control(9)]);
    assert_eq!(near.controllers.lost(), 3);
}

/// Who dropped which value, in the order they were dropped.
type Drops = Arc<Mutex<Vec<(u64, ThreadId)>>>;

/// A value that records the thread it is dropped on.
struct Marked {
    tag: u64,
    drops: Drops,
}

impl Drop for Marked {
    fn drop(&mut self) {
        let thread = thread::current().id();
        self.drops.lock().unwrap().push((self.tag, thread));
    }
}

fn dropped(drops: &Drops) -> Vec<(u64, ThreadId)> {
    drops.lock().unwrap().clone()
}

#[test]
fn what_the_far_side_lets_go_of_is_dropped_on_the_near_sides_thread() {
    let drops = Drops::default();
    let near_thread = thread::current().id();
    let marked = |tag| {
        Some(Marked {
            tag,
            drops: Arc::clone(&drops),
        })
    };
    let (mut publisher, taker) = newest::<Option<Marked>>();
    // The far side takes up on a thread of its own each time.
    let take_up = |(mut taker, mut held): (Taker<_>, Option<Marked>)| {
        thread::spawn(move || {
            assert!(taker.take_up(&mut held));
            (taker, held)
        })
        .join()
        .unwrap()
    };
    let far = (taker, None);
    let near = |tags: &[u64]| {
        tags.iter()
            .map(|&tag| (tag, near_thread))
            .collect::<Vec<_>>()
    };

    publisher.publish(marked(1));
    let far = take_up(far);
    publisher.publish(marked(2));
    // Taking up 2, the far side lets go of 1.
    let far = take_up(far);
    publisher.publish(marked(3));
    // Taking up 3, it hands 1 back.
    let far = take_up(far);
    assert_eq!(dropped(&drops), near(&[]));
    // The next publish drops it.
    publisher.publish(marked(4));
    assert_eq!(dropped(&drops), near(&[1]));
    let far = take_up(far);
    publisher.publish(marked(5));
    assert_eq!(dropped(&drops), near(&[1, 2]));
    // One never taken up is dropped by the publish that replaces it.
    publisher.publish(marked(6));
    assert_eq!(dropped(&drops), near(&[1, 2, 5]));
    let (taker, held) = take_up(far);
    assert_eq!(held.as_ref().map(|held| held.tag), Some(6));
    assert_eq!(dropped(&drops), near(&[1, 2, 5]));

    drop((taker, held, publisher));
    let mut all = dropped(&drops);
    all.sort_by_key(|&(tag, _)| tag);
    assert_eq!(all, near(&[1, 2, 3, 4, 5, 6]));
}

#[test]
fn two_threads_pass_every_command_once_in_order() {
    const SENT: u64 = 100_000;
    let (mut near, mut far) = open();
    thread::scope(|scope| {
        scope.spawn(move || {
            for step in 0..SENT {
                let mut command = Command::Seek(step);
                while let Err(Full(back)) = near.commands.send(command) {
                    command = back;
                    spin_loop();
                }
            }
        });
        let mut next = 0;
        while next < SENT {
            match far.commands.receive() {
                Some(command) => {
                    assert_eq!(command, Command::Seek(next));
                    next += 1;
                }
                None => spin_loop(),
            }
        }
    });
    assert_eq!(far.commands.receive(), None);
}

#[test]
fn two_threads_pass_controller_messages_in_order_and_count_every_one_lost() {
    const SENT: usize = 128 * 128;
    let (mut near, mut far) = open();
    let mut received = Vec::new();
    thread::scope(|scope| {
        let midi = scope.spawn(move || {
            for sent in 0..SENT {
                far.controllers.send(control(sent));
            }
        });
        while !midi.is_finished() {
            received.extend(near.controllers.drain().into_iter().map(count));
        }
    });
    received.extend(near.controllers.drain().into_iter().map(count));
    let lost = usize::try_from(near.controllers.lost()).unwrap();
    // In order and none twice, and what did not arrive was counted.
    assert!(received.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(received.len() + lost, SENT);
}

#[test]
fn two_threads_take_up_ever_newer_scores_and_drop_each_once_on_the_near_side() {
    const PUBLISHED: u64 = 20_000;
    let drops = Drops::default();
    let near_thread = thread::current().id();
    let (mut publisher, mut taker) = newest::<Option<Marked>>();
    let far = thread::scope(|scope| {
        let far = scope.spawn(move || {
            let mut held: Option<Marked> = None;
            let mut seen = Vec::new();
            while seen.last() != Some(&PUBLISHED) {
                if taker.take_up(&mut held) {
                    seen.extend(held.as_ref().map(|held| held.tag));
                } else {
                    spin_loop();
                }
            }
            (taker, held, seen)
        });
        for tag in 1..=PUBLISHED {
            let drops = Arc::clone(&drops);
            publisher.publish(Some(Marked { tag, drops }));
        }
        far.join().unwrap()
    });
    let (taker, held, seen) = far;
    // Never one twice, never an older one after a newer, and the last one published.
    assert!(seen.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(seen.last(), Some(&PUBLISHED));
    assert!(dropped(&drops)
        .iter()
        .all(|&(_, thread)| thread == near_thread));
    drop((taker, held, publisher));
    let mut all: Vec<_> = dropped(&drops).into_iter().map(|(tag, _)| tag).collect();
    all.sort_unstable();
    assert_eq!(all, (1..=PUBLISHED).collect::<Vec<_>>());
}

#[test]
fn a_score_is_never_played_before_its_samples() {
    const ROUNDS: u64 = 20_000;
    let sample = a_sample();
    let made: Vec<_> = (1..=ROUNDS)
        .map(|round| (samples(round, &sample), score(round)))
        .collect();
    let (mut near, mut far) = open();
    thread::scope(|scope| {
        scope.spawn(move || {
            for (samples, score) in made {
                near.scores.load(samples);
                near.scores.publish(score);
            }
        });
        let (mut score, mut samples) = (None, SampleBank::default());
        while score.as_ref().map(score_tag) != Some(ROUNDS) {
            far.scores.take_up(&mut score, &mut samples);
            if let Some(score) = &score {
                assert!(samples_tag(&samples) >= score_tag(score));
            }
        }
    });
}
