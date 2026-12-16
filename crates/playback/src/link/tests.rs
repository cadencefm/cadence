use super::*;
use crate::score::{Builder, Span, Tempo};
use crate::sound::Sound;
use cadence_dsp::sampler_voice::SampleFrames;
use cadence_dsp::tempo::Bpm;
use cadence_id::{ModuleId, ZoneId};
use cadence_sound::mixer::{LiveFlags, Mixer, Strip};
use cadence_sound::sample::{ModuleSampleKey, SampleData, SampleMetadata};
use cadence_testkit::heap_probe::assert_no_heap_operations;
use std::hint::spin_loop;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::Mutex;
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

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
    sendable::<Newest<Played>>();
    sendable::<Publisher<Played>>();
    sendable::<Taker<Played>>();
    sendable::<RingSink<ControllerEvent>>();
    sendable::<RingFeed<ControllerEvent>>();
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
fn a_command_queue_distinguishes_full_from_a_gone_far_side() {
    let (mut near, mut far) = open();
    assert!(!near.commands.far_side_gone());
    for step in 0..COMMANDS as u64 {
        near.commands.send(Command::Seek(step)).unwrap();
    }
    // The 1025th finds no room while the far side is still alive.
    assert_eq!(
        near.commands.send(Command::Seek(1024)),
        Err(Unsent::Full(Command::Seek(1024)))
    );
    assert!(!near.commands.far_side_gone());

    assert_eq!(far.commands.receive(), Some(Command::Seek(0)));
    // One taken makes room for one.
    near.commands.send(Command::Seek(1024)).unwrap();
    assert_eq!(
        near.commands.send(Command::Seek(1025)),
        Err(Unsent::Full(Command::Seek(1025)))
    );
    let received: Vec<_> = std::iter::from_fn(|| far.commands.receive()).collect();
    let steps: Vec<_> = (1..=1024).map(Command::Seek).collect();
    assert_eq!(received, steps);

    // Dropping the far side reports Gone even when the queue has room.
    drop(far.commands);
    assert!(near.commands.far_side_gone());
    assert_eq!(
        near.commands.send(Command::Play),
        Err(Unsent::Gone(Command::Play))
    );

    // Dropping the far side while the queue is full also reports Gone, not Full.
    let (mut near, far) = open();
    for step in 0..COMMANDS as u64 {
        near.commands.send(Command::Seek(step)).unwrap();
    }
    drop(far.commands);
    assert!(near.commands.far_side_gone());
    assert_eq!(
        near.commands.send(Command::Stop),
        Err(Unsent::Gone(Command::Stop))
    );
}

#[test]
fn a_score_and_its_sample_bank_arrive_together_and_unseen_pairs_are_replaced() {
    let (mut near, mut far) = open();
    let sample = a_sample();
    let mut held = None;
    // Nothing is held before anything is published.
    assert!(!far.scores.take_up(&mut held));
    assert!(held.is_none());

    near.scores.publish(score(1), samples(1, &sample));
    near.scores.publish(score(2), samples(2, &sample));
    assert!(far.scores.take_up(&mut held));
    let played = held.as_ref().unwrap();
    assert_eq!(score_tag(&played.score), 2);
    assert_eq!(samples_tag(&played.samples), 2);

    // Nothing newer: nothing changes.
    assert!(!far.scores.take_up(&mut held));
    let played = held.as_ref().unwrap();
    assert_eq!(score_tag(&played.score), 2);
    assert_eq!(samples_tag(&played.samples), 2);

    // A replacement always carries both its score and its bank as one value.
    near.scores.publish(score(3), samples(3, &sample));
    assert!(far.scores.take_up(&mut held));
    let played = held.as_ref().unwrap();
    assert_eq!(score_tag(&played.score), 3);
    assert_eq!(samples_tag(&played.samples), 3);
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
        frames: step * 512,
        meters: Meters::SILENT,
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
fn controller_messages_past_a_full_queue_are_counted_per_drain_and_in_total() {
    let (mut near, mut far) = open();
    for sent in 0..CONTROLLER_MESSAGES + 3 {
        far.controllers.send(control(sent));
    }
    let (drained, lost) = near.controllers.drain().into_parts();
    // The first 4096 arrive, oldest first; the three after them are lost.
    let counts: Vec<_> = drained.into_iter().map(count).collect();
    assert_eq!(counts, (0..CONTROLLER_MESSAGES).collect::<Vec<_>>());
    assert_eq!(lost.count(), 3);
    assert!(lost.any());
    assert_eq!(near.controllers.lost(), 3);

    // A subsequent drain with no new overflow reports zero lost since the last drain.
    let (drained, lost) = near.controllers.drain().into_parts();
    assert!(drained.is_empty());
    assert_eq!(lost, Lost::ZERO);
    assert!(!lost.any());

    far.controllers.send(control(9));
    let (drained, lost) = near.controllers.drain().into_parts();
    assert_eq!(drained, [control(9)]);
    assert_eq!(lost, Lost::ZERO);
    assert_eq!(near.controllers.lost(), 3);

    // Another overflow reports only the newly lost messages in the drain, while total grows.
    for sent in 0..CONTROLLER_MESSAGES + 2 {
        far.controllers.send(control(sent));
    }
    let (drained, lost) = near.controllers.drain().into_parts();
    assert_eq!(drained.len(), CONTROLLER_MESSAGES);
    assert_eq!(lost.count(), 2);
    assert!(lost.any());
    assert_eq!(near.controllers.lost(), 5);

    // A single lost message also sets `Lost::any()`.
    for sent in 0..CONTROLLER_MESSAGES + 1 {
        far.controllers.send(control(sent));
    }
    let (drained, lost) = near.controllers.drain().into_parts();
    assert_eq!(drained.len(), CONTROLLER_MESSAGES);
    assert_eq!(lost.count(), 1);
    assert!(lost.any());
    assert_eq!(near.controllers.lost(), 6);
}

/// Tracks live values, drop order, and rejects drops off the owning thread when required.
struct Tracker {
    live: AtomicUsize,
    near_thread: Option<ThreadId>,
    drops: Mutex<Vec<(u64, ThreadId)>>,
}

impl Tracker {
    fn strict(near_thread: ThreadId) -> Arc<Self> {
        Arc::new(Self {
            live: AtomicUsize::new(0),
            near_thread: Some(near_thread),
            drops: Mutex::new(Vec::new()),
        })
    }

    fn any_thread() -> Arc<Self> {
        Arc::new(Self {
            live: AtomicUsize::new(0),
            near_thread: None,
            drops: Mutex::new(Vec::new()),
        })
    }

    fn make(self: &Arc<Self>, tag: u64) -> Tracked {
        self.live.fetch_add(1, Ordering::Relaxed);
        Tracked {
            tag,
            tracker: Arc::clone(self),
        }
    }

    fn live(&self) -> usize {
        self.live.load(Ordering::Relaxed)
    }

    fn dropped(&self) -> Vec<(u64, ThreadId)> {
        self.drops.lock().unwrap().clone()
    }
}

struct Tracked {
    tag: u64,
    tracker: Arc<Tracker>,
}

impl Drop for Tracked {
    fn drop(&mut self) {
        let thread = thread::current().id();
        if let Some(expected) = self.tracker.near_thread {
            assert_eq!(
                thread, expected,
                "value {} was dropped off the near thread",
                self.tag
            );
        }
        self.tracker.live.fetch_sub(1, Ordering::Relaxed);
        self.tracker.drops.lock().unwrap().push((self.tag, thread));
    }
}

#[test]
fn one_reclaim_frees_a_replaced_value_and_the_far_side_never_drops() {
    let near_thread = thread::current().id();
    let tracker = Tracker::strict(near_thread);
    let Newest {
        mut near,
        far: taker,
    } = Newest::<Tracked>::open();

    // Every far-side call runs on another thread; dropping a `Tracked` there would panic.
    let take_up = |(mut taker, mut held): (Taker<Tracked>, Option<Tracked>), expect: bool| {
        thread::spawn(move || {
            assert_eq!(taker.take_up(&mut held), expect);
            (taker, held)
        })
        .join()
        .unwrap()
    };

    let far = (taker, None);
    near.publish(tracker.make(1));
    assert_eq!(tracker.live(), 1);
    let far = take_up(far, true);
    assert_eq!(far.1.as_ref().unwrap().tag, 1);
    assert_eq!(tracker.live(), 1);

    // Replacing a value and taking up puts the old value in the return ring: zero far drops.
    near.publish(tracker.make(2));
    assert_eq!(tracker.live(), 2);
    let far = take_up(far, true);
    assert_eq!(far.1.as_ref().unwrap().tag, 2);
    assert_eq!(tracker.live(), 2);

    // One tick (`reclaim`) frees the replaced value immediately with no further publish.
    near.reclaim();
    assert_eq!(tracker.live(), 1);
    assert_eq!(tracker.dropped(), [(1, near_thread)]);

    // A value replaced before the far side takes it up is dropped immediately on publish.
    near.publish(tracker.make(3));
    near.publish(tracker.make(4));
    assert_eq!(tracker.live(), 2);
    assert_eq!(tracker.dropped(), [(1, near_thread), (3, near_thread)]);
    let far = take_up(far, true);
    assert_eq!(far.1.as_ref().unwrap().tag, 4);
    near.reclaim();
    assert_eq!(tracker.live(), 1);

    // Filling the bounded return ring causes the far side to hold off without dropping.
    let mut far = far;
    for step in 0..RETURNED as u64 {
        let tag = 10 + step;
        near.publish(tracker.make(tag));
        far = take_up(far, true);
        assert_eq!(far.1.as_ref().unwrap().tag, tag);
    }
    let last_taken = 10 + RETURNED as u64 - 1;
    assert_eq!(tracker.live(), 1 + RETURNED);

    // One more publish cannot be taken up while the return ring is full.
    near.publish(tracker.make(100));
    far = take_up(far, false);
    assert_eq!(far.1.as_ref().unwrap().tag, last_taken);
    assert_eq!(tracker.live(), 2 + RETURNED);

    // One reclaim drains the whole return ring, unblocking the next take_up.
    near.reclaim();
    assert_eq!(tracker.live(), 2);
    far = take_up(far, true);
    assert_eq!(far.1.as_ref().unwrap().tag, 100);
    near.reclaim();
    assert_eq!(tracker.live(), 1);

    // When the far end is dropped while an untaken value sits in the transfer slot,
    // dropping the far end drops nothing on the far thread and one reclaim frees it on near.
    near.publish(tracker.make(101));
    assert_eq!(tracker.live(), 2);
    let (taker, held) = far;
    thread::spawn(move || drop(taker)).join().unwrap();
    near.reclaim();
    assert_eq!(tracker.live(), 1);

    // Publishing after the far end is gone drops the new value immediately.
    near.publish(tracker.make(102));
    assert_eq!(tracker.live(), 1);

    drop(held);
    drop(near);
    assert_eq!(tracker.live(), 0);
}

#[test]
fn dropping_both_ends_of_newest_in_either_order_frees_every_value() {
    // Populate held, return ring, and transfer slot, then drop far before near.
    let tracker = Tracker::any_thread();
    {
        let Newest { mut near, mut far } = Newest::<Tracked>::open();
        let mut held = None;
        near.publish(tracker.make(1));
        assert!(far.take_up(&mut held));
        near.publish(tracker.make(2));
        assert!(far.take_up(&mut held)); // 1 in return ring, 2 held
        near.publish(tracker.make(3)); // 3 in transfer slot
        assert_eq!(tracker.live(), 3);
        drop(held);
        drop(far);
        drop(near);
    }
    assert_eq!(tracker.live(), 0);

    // Same state, dropping near before far.
    let tracker = Tracker::any_thread();
    {
        let Newest { mut near, mut far } = Newest::<Tracked>::open();
        let mut held = None;
        near.publish(tracker.make(1));
        assert!(far.take_up(&mut held));
        near.publish(tracker.make(2));
        assert!(far.take_up(&mut held)); // 1 in return ring, 2 held
        near.publish(tracker.make(3)); // 3 in transfer slot
        assert_eq!(tracker.live(), 3);
        drop(near);
        drop(held);
        drop(far);
    }
    assert_eq!(tracker.live(), 0);
}

#[test]
fn two_threads_pass_every_command_once_in_order() {
    const SENT: u64 = 100_000;
    let deadline = Instant::now() + Duration::from_secs(10);
    let (mut near, mut far) = open();
    thread::scope(|scope| {
        scope.spawn(move || {
            for step in 0..SENT {
                let mut command = Command::Seek(step);
                while let Err(Unsent::Full(back)) = near.commands.send(command) {
                    assert!(Instant::now() < deadline, "command producer timed out");
                    command = back;
                    spin_loop();
                }
            }
        });
        let mut next = 0;
        while next < SENT {
            assert!(Instant::now() < deadline, "command consumer timed out");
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
    let deadline = Instant::now() + Duration::from_secs(10);
    let (mut near, mut far) = open();
    let mut received = Vec::new();
    let mut lost_by_drains = 0_u64;
    thread::scope(|scope| {
        let midi = scope.spawn(move || {
            for sent in 0..SENT {
                far.controllers.send(control(sent));
            }
        });
        while !midi.is_finished() {
            assert!(Instant::now() < deadline, "controller drain timed out");
            let (items, lost) = near.controllers.drain().into_parts();
            received.extend(items.into_iter().map(count));
            lost_by_drains += lost.count();
        }
    });
    let (items, lost) = near.controllers.drain().into_parts();
    received.extend(items.into_iter().map(count));
    lost_by_drains += lost.count();
    let total_lost = near.controllers.lost();
    assert_eq!(lost_by_drains, total_lost);
    // In order and none twice, and what did not arrive was counted.
    assert!(received.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(received.len() + usize::try_from(total_lost).unwrap(), SENT);
}

#[test]
fn two_threads_take_up_ever_newer_values_and_drop_each_once_on_the_near_side() {
    const PUBLISHED: u64 = 20_000;
    let deadline = Instant::now() + Duration::from_secs(10);
    let near_thread = thread::current().id();
    let tracker = Tracker::strict(near_thread);
    let Newest {
        mut near,
        far: mut taker,
    } = Newest::<Tracked>::open();
    let published_all = AtomicBool::new(false);
    let far_finished = AtomicBool::new(false);

    let (taker, held, seen) = thread::scope(|scope| {
        let far = scope.spawn(|| {
            let mut held: Option<Tracked> = None;
            let mut seen = Vec::new();
            let mut after_done = 0_u32;
            while seen.last() != Some(&PUBLISHED) {
                if taker.take_up(&mut held) {
                    seen.extend(held.as_ref().map(|held| held.tag));
                    after_done = 0;
                } else if published_all.load(Ordering::Acquire) {
                    after_done += 1;
                    if after_done >= 10_000 || Instant::now() >= deadline {
                        break;
                    }
                    thread::yield_now();
                } else {
                    if Instant::now() >= deadline {
                        break;
                    }
                    spin_loop();
                }
            }
            far_finished.store(true, Ordering::Release);
            (taker, held, seen)
        });
        for tag in 1..=PUBLISHED {
            near.publish(tracker.make(tag));
            near.reclaim();
        }
        published_all.store(true, Ordering::Release);
        while !far_finished.load(Ordering::Acquire) && Instant::now() < deadline {
            near.reclaim();
            spin_loop();
        }
        near.reclaim();
        far.join().unwrap()
    });

    // Never one twice, never an older one after a newer, and the last one published.
    assert!(seen.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(seen.last(), Some(&PUBLISHED));
    assert!(tracker
        .dropped()
        .iter()
        .all(|&(_, thread)| thread == near_thread));
    drop((taker, held, near));
    assert_eq!(tracker.live(), 0);
    let mut all: Vec<_> = tracker.dropped().into_iter().map(|(tag, _)| tag).collect();
    all.sort_unstable();
    assert_eq!(all, (1..=PUBLISHED).collect::<Vec<_>>());
}

#[test]
fn two_threads_always_see_each_score_with_its_own_sample_bank() {
    const ROUNDS: u64 = 10_000;
    let deadline = Instant::now() + Duration::from_secs(10);
    let sample = a_sample();
    let made: Vec<_> = (1..=ROUNDS)
        .map(|round| (score(round), samples(round, &sample)))
        .collect();
    let (mut near, mut far) = open();
    let published_all = AtomicBool::new(false);
    let far_finished = AtomicBool::new(false);

    let last = thread::scope(|scope| {
        let producer = scope.spawn(|| {
            for (score, samples) in made {
                near.scores.publish(score, samples);
                near.scores.reclaim();
            }
            published_all.store(true, Ordering::Release);
            while !far_finished.load(Ordering::Acquire) && Instant::now() < deadline {
                near.scores.reclaim();
                spin_loop();
            }
            near.scores.reclaim();
        });

        let mut held: Option<Played> = None;
        let mut last = 0_u64;
        let mut after_done = 0_u32;
        while last != ROUNDS {
            if far.scores.take_up(&mut held) {
                let played = held.as_ref().unwrap();
                let s_tag = score_tag(&played.score);
                let b_tag = samples_tag(&played.samples);
                assert_eq!(
                    s_tag, b_tag,
                    "score {s_tag} was paired with sample bank {b_tag}"
                );
                assert!(s_tag > last, "score went backwards from {last} to {s_tag}");
                last = s_tag;
                after_done = 0;
            } else if published_all.load(Ordering::Acquire) {
                after_done += 1;
                if after_done >= 10_000 || Instant::now() >= deadline {
                    break;
                }
                thread::yield_now();
            } else {
                if Instant::now() >= deadline {
                    break;
                }
                spin_loop();
            }
        }
        far_finished.store(true, Ordering::Release);
        producer.join().unwrap();
        last
    });

    assert_eq!(last, ROUNDS);
}

#[test]
fn dropping_publisher_while_taker_lives_frees_returned_values_on_near_thread() {
    let near_thread = thread::current().id();
    let tracker = Tracker::strict(near_thread);
    let Newest {
        mut near,
        far: mut taker,
    } = Newest::<Tracked>::open();
    let mut held = None;

    // Publish and take up enough times to fill the return ring while `taker` still lives.
    near.publish(tracker.make(0));
    assert!(taker.take_up(&mut held));
    for tag in 1..=RETURNED as u64 {
        near.publish(tracker.make(tag));
        assert!(taker.take_up(&mut held));
    }
    assert_eq!(tracker.live(), 1 + RETURNED);

    // Dropping the near end immediately reclaims every already-returned value on the near
    // thread without waiting for `taker` to drop.
    drop(near);
    assert_eq!(tracker.live(), 1);
    let dropped = tracker.dropped();
    assert_eq!(dropped.len(), RETURNED);
    assert!(dropped.iter().all(|&(_, thread)| thread == near_thread));

    drop((held, taker));
    assert_eq!(tracker.live(), 0);
}

#[test]
fn concurrent_overflow_never_leaves_held_keys_stuck_when_silenced_after_drain() {
    #[derive(Clone, Copy)]
    enum KeyEvent {
        Down(usize),
        Up(usize),
    }

    const ROUNDS: usize = 400;
    const PAIRS: usize = 128;
    let deadline = Instant::now() + Duration::from_secs(10);

    for round in 0..ROUNDS {
        let (mut sink, mut feed) = lossy_ring::<KeyEvent>(16);
        let mut held = vec![false; PAIRS];
        let mut saw_loss = false;

        let apply = |events: &[KeyEvent], lost: Lost, held: &mut [bool]| {
            for &event in events {
                match event {
                    KeyEvent::Down(id) => held[id] = true,
                    KeyEvent::Up(id) => held[id] = false,
                }
            }
            if lost.any() {
                held.fill(false);
            }
        };

        thread::scope(|scope| {
            let producer = scope.spawn(move || {
                for id in 0..PAIRS {
                    sink.send(KeyEvent::Down(id));
                    sink.send(KeyEvent::Up(id));
                }
            });
            while !producer.is_finished() {
                assert!(Instant::now() < deadline, "round {round} timed out");
                let (events, lost) = feed.drain().into_parts();
                saw_loss |= lost.any();
                apply(&events, lost, &mut held);
                if events.is_empty() && !lost.any() {
                    spin_loop();
                }
            }
        });
        let (events, lost) = feed.drain().into_parts();
        saw_loss |= lost.any();
        apply(&events, lost, &mut held);

        let stuck: Vec<usize> = held
            .iter()
            .enumerate()
            .filter_map(|(id, &down)| down.then_some(id))
            .collect();
        assert!(
            stuck.is_empty(),
            "round {round} left stuck keys after drain+silence: {stuck:?} (saw_loss={saw_loss})"
        );
    }
}

#[test]
fn every_data_byte_numbers_the_note_of_its_number() {
    for byte in 0..=U7::MAX.get() {
        let note = MidiNote::from(U7::new(byte).unwrap());
        assert_eq!(note.get(), byte);
    }
}

#[test]
fn far_score_take_up_performs_no_heap_operations() {
    let (mut near, mut far) = open();
    let sample = a_sample();
    let mut held: Option<Played> = None;

    // Empty check does not touch the heap.
    assert!(!assert_no_heap_operations(|| far.scores.take_up(&mut held)));
    assert!(held.is_none());

    // Initial take-up and idle repeat check do not touch the heap.
    near.scores.publish(score(1), samples(1, &sample));
    assert!(assert_no_heap_operations(|| far.scores.take_up(&mut held)));
    assert!(!assert_no_heap_operations(|| far.scores.take_up(&mut held)));
    assert_eq!(score_tag(&held.as_ref().unwrap().score), 1);

    // Replacing a held score pushes the old one onto the return ring with zero frees,
    // all the way until the return ring is full.
    for tag in 2..=(RETURNED as u64 + 1) {
        near.scores.publish(score(tag), samples(tag, &sample));
        assert!(assert_no_heap_operations(|| far.scores.take_up(&mut held)));
    }
    assert_eq!(
        score_tag(&held.as_ref().unwrap().score),
        RETURNED as u64 + 1
    );

    // Once the return ring is full, holding off also performs zero heap operations.
    near.scores.publish(score(999), samples(999, &sample));
    assert!(!assert_no_heap_operations(|| far.scores.take_up(&mut held)));
    assert_eq!(
        score_tag(&held.as_ref().unwrap().score),
        RETURNED as u64 + 1
    );

    near.scores.reclaim();
    drop(held);
}

#[test]
fn far_commands_receive_performs_no_heap_operations() {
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

    assert_eq!(assert_no_heap_operations(|| far.commands.receive()), None);

    for command in sent {
        near.commands.send(command).unwrap();
    }

    let mut received = [None; 6];
    let trailing = assert_no_heap_operations(|| {
        for slot in &mut received {
            *slot = far.commands.receive();
        }
        far.commands.receive()
    });

    assert_eq!(received, sent.map(Some));
    assert_eq!(trailing, None);
}

#[test]
fn controller_sink_send_performs_no_heap_operations() {
    let (mut near, mut far) = open();
    let note_on = ControllerEvent::NoteOn {
        note: MidiNote::nearest(60),
        velocity: U7::new(100).unwrap(),
    };
    let note_off = ControllerEvent::NoteOff {
        note: MidiNote::nearest(60),
    };
    let cc = control(7);

    // Exercise both normal ring pushes and overflow counting past capacity.
    assert_no_heap_operations(|| {
        far.controllers.send(note_on);
        far.controllers.send(note_off);
        for _ in 2..CONTROLLER_MESSAGES + 8 {
            far.controllers.send(cc);
        }
    });

    let (drained, lost) = near.controllers.drain().into_parts();
    assert_eq!(drained.len(), CONTROLLER_MESSAGES);
    assert_eq!(drained[0], note_on);
    assert_eq!(drained[1], note_off);
    assert_eq!(lost.count(), 8);
}

#[test]
fn telemetry_publish_and_latest_perform_no_heap_operations() {
    let (mut near, mut far) = open();
    let mut meters = Meters::SILENT;
    meters.set_master(StereoLevel::new(0.5, 0.25));
    meters.set_rack(RackId::new(1).unwrap(), StereoLevel::new(0.4, 0.3));
    let first = Telemetry {
        transport: Transport {
            playing: true,
            step: 4,
        },
        frames: 512,
        meters: Meters::SILENT,
    };
    let second = Telemetry {
        transport: Transport {
            playing: true,
            step: 8,
        },
        frames: 1024,
        meters,
    };

    let (empty, latest, after) = assert_no_heap_operations(|| {
        let empty = near.telemetry.latest();
        far.telemetry.publish(first);
        far.telemetry.publish(second);
        let latest = near.telemetry.latest();
        let after = near.telemetry.latest();
        (empty, latest, after)
    });

    assert_eq!(empty, None);
    assert_eq!(latest, Some(second));
    assert_eq!(after, None);
}

#[test]
fn stereo_level_snaps_non_finite_and_sub_floor_to_positive_zero() {
    let silent = StereoLevel::SILENT;
    assert!(silent.is_silent());
    assert_eq!(silent.left().to_bits(), 0.0_f32.to_bits());
    assert_eq!(silent.right().to_bits(), 0.0_f32.to_bits());
    assert_eq!(silent.mono(), 0.0);

    for bad in [
        0.0_f32,
        -0.0,
        1e-8,
        -1e-8,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ] {
        let level = StereoLevel::new(bad, bad);
        assert_eq!(level, StereoLevel::SILENT, "bad={bad:?}");
        assert_eq!(level.left().to_bits(), 0.0_f32.to_bits());
        assert_eq!(level.right().to_bits(), 0.0_f32.to_bits());
    }

    let heard = StereoLevel::new(-0.25, 0.75);
    assert!(!heard.is_silent());
    assert_eq!(heard.left(), 0.25);
    assert_eq!(heard.right(), 0.75);
    assert_eq!(heard.mono(), 0.75);
    assert_eq!(
        heard.max(StereoLevel::new(0.5, 0.1)),
        StereoLevel::new(0.5, 0.75)
    );
}

#[test]
fn meters_store_sorted_active_racks_up_to_cap_and_canonicalize_silence() {
    let mut meters = Meters::default();
    assert!(meters.is_silent());
    assert_eq!(meters, Meters::SILENT);

    let r1 = RackId::new(1).unwrap();
    let r3 = RackId::new(3).unwrap();
    let r2 = RackId::new(2).unwrap();
    let absent = RackId::new(99).unwrap();

    // Setting an absent rack to exact silence keeps meters empty and canonical.
    meters.set_rack(absent, StereoLevel::SILENT);
    assert!(meters.is_silent());
    assert!(meters.entries().is_empty());

    // Inserting out of order keeps canonical sorted order regardless of insertion order.
    meters.set_rack(r3, StereoLevel::new(0.3, 0.1));
    meters.set_rack(r1, StereoLevel::new(0.1, 0.2));
    meters.record_rack(r2, StereoLevel::new(0.4, 0.5));
    meters.record_rack(r2, StereoLevel::new(0.2, 0.8));
    meters.set_rack(absent, StereoLevel::SILENT);
    assert!(!meters.is_silent());
    assert_eq!(meters.rack(r1), StereoLevel::new(0.1, 0.2));
    assert_eq!(meters.rack(r2), StereoLevel::new(0.4, 0.8));
    assert_eq!(meters.rack(r3), StereoLevel::new(0.3, 0.1));
    assert_eq!(
        meters.entries(),
        &[
            (r1, StereoLevel::new(0.1, 0.2)),
            (r2, StereoLevel::new(0.4, 0.8)),
            (r3, StereoLevel::new(0.3, 0.1)),
        ]
    );

    // Same contents built in ascending order compare equal.
    let mut ascending = Meters::SILENT;
    ascending.set_rack(r1, StereoLevel::new(0.1, 0.2));
    ascending.set_rack(r2, StereoLevel::new(0.4, 0.8));
    ascending.set_rack(r3, StereoLevel::new(0.3, 0.1));
    assert_eq!(meters, ascending);

    // Clearing all active racks returns strictly to Meters::SILENT.
    meters.set_rack(r2, StereoLevel::SILENT);
    meters.set_rack(r1, StereoLevel::SILENT);
    meters.set_rack(r3, StereoLevel::SILENT);
    assert!(meters.is_silent());
    assert_eq!(meters, Meters::SILENT);

    // Up to MAX_RACKS entries fit with zero heap operations; extras are ignored cleanly.
    let overflow = RackId::new(MAX_RACKS as u64 + 1).unwrap();
    assert_no_heap_operations(|| {
        for n in 1..=MAX_RACKS as u64 {
            let id = RackId::new(n).unwrap();
            meters.set_rack(id, StereoLevel::new(0.5, 0.5));
        }
        meters.set_rack(overflow, StereoLevel::new(0.9, 0.9));
    });
    assert_eq!(meters.entries().len(), MAX_RACKS);
    assert_eq!(meters.rack(overflow), StereoLevel::SILENT);
}

#[test]
fn taker_take_with_exchanges_and_returns_replaced_value_without_heap_ops() {
    let near_thread = thread::current().id();
    let tracker = Tracker::strict(near_thread);
    let Newest {
        mut near,
        far: mut taker,
    } = Newest::<Tracked>::open();

    near.publish(tracker.make(1));
    let mut held: Option<Tracked> = None;
    let first_taken = assert_no_heap_operations(|| taker.take_with(|inc| held.replace(inc)));
    assert!(first_taken);
    assert_eq!(held.as_ref().unwrap().tag, 1);

    near.publish(tracker.make(2));
    let second_taken = assert_no_heap_operations(|| taker.take_with(|inc| held.replace(inc)));
    assert!(second_taken);
    assert_eq!(held.as_ref().unwrap().tag, 2);
    assert_eq!(tracker.live(), 2);

    near.reclaim();
    assert_eq!(tracker.live(), 1);
    assert_eq!(tracker.dropped(), [(1, near_thread)]);

    drop((held, taker, near));
    assert_eq!(tracker.live(), 0);
}
