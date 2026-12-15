//! The step clock of a playing score, and the notes that start partway into a step or
//! in the step after their own.

use crate::voices::Played;
use cadence_dsp::noise::{fold_seed, mix_seed, SECONDARY_WEYL_SALT_32};
use cadence_id::{LaneId, RackId};
use cadence_playback::score::{Lock, Score, Sounded};
use cadence_playback::sound::Sound;
use cadence_sound::control::MAX_NOTE_CONTROLS;
use cadence_sound::mixer::MAX_RACKS;
use std::num::NonZeroUsize;

/// How many notes can wait at once for their place in a step. A note starts no later
/// than the step after its own, so those that wait are the late notes of the step
/// playing and those the step before it pushed into it.
pub const MOST_WAITING: usize = 256;
/// The latest in a step, as a part of it, that a note still starts with the step.
const WITH_THE_STEP: f32 = 1e-4;
/// How near the end of a step the clock counts the next as due.
const DUE: f64 = 1e-9;

/// How many frames a step lasts: at least one.
fn step_frames(step_seconds: f64, sample_rate: f64) -> f64 {
    (step_seconds * sample_rate).max(1.0)
}

/// The locks of a note that waits. They are copied, since the score they came from
/// may have been replaced by the time the note starts.
#[derive(Clone, Copy)]
struct Kept {
    locks: [Lock; MAX_NOTE_CONTROLS],
    len: usize,
}

impl Kept {
    /// These locks, when there are any. A score gives a note no more than
    /// [`MAX_NOTE_CONTROLS`].
    fn of(locks: &[Lock]) -> Option<Self> {
        let first = *locks.first()?;
        let len = locks.len().min(MAX_NOTE_CONTROLS);
        let mut kept = [first; MAX_NOTE_CONTROLS];
        kept[..len].copy_from_slice(&locks[..len]);
        Some(Self { locks: kept, len })
    }
}

/// A note that starts partway into its step, or in the step after it, waiting for its
/// frame.
#[derive(Clone, Copy)]
struct Waiting {
    /// The frame it starts on, once the step it starts in has begun: none while it
    /// waits for the step after its own.
    due: Option<u64>,
    step: u64,
    /// When it starts, past the start of its step, in steps.
    start: f32,
    /// Which of its rack's notes in the step it is, in the order they are written.
    turn: u32,
    seed: u32,
    /// The rack that plays it. It is found again when the note starts, since the
    /// racks may have been put in another order, or the rack taken away, meanwhile.
    rack: RackId,
    lane: Option<LaneId>,
    tones: Sounded,
    locks: Option<Kept>,
}

impl Waiting {
    fn locks(&self) -> &[Lock] {
        self.locks
            .as_ref()
            .map_or(&[], |kept| &kept.locks[..kept.len])
    }

    /// Where on the transport it starts, in steps.
    fn position(&self) -> f64 {
        self.step as f64 + f64::from(self.start)
    }
}

/// How many frames into a step something a part of the way through it starts: not on
/// the step's own frame, which is the step's, and before the next step.
fn frames_into(within: f32, step_frames: f64) -> u64 {
    let latest = (step_frames.floor() as u64).saturating_sub(1).max(1);
    let after = (f64::from(within) * step_frames).round() as u64;
    after.clamp(1, latest)
}

/// The clock that says when each step of a score is due, and the notes of the step
/// that start after it.
///
/// Made once, with the waiting notes on the heap; nothing it does afterwards
/// allocates.
pub struct Scheduler {
    /// How many frames the clock has counted since it was last reset.
    frame: u64,
    /// How far through the step the clock is: from 0 at its start, and at 1 the next
    /// step is due.
    phase: f64,
    /// The transport step last played, or the one playing starts from.
    step: u64,
    waiting: Box<[Option<Waiting>]>,
    waiting_count: usize,
    /// The frame the first of the waiting notes starts on.
    earliest: u64,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl Scheduler {
    pub fn new() -> Self {
        Self {
            frame: 0,
            phase: 1.0,
            step: 0,
            waiting: vec![None; MOST_WAITING].into_boxed_slice(),
            waiting_count: 0,
            earliest: u64::MAX,
        }
    }

    /// Drops every note that waits.
    pub fn drop_waiting(&mut self) {
        if self.waiting_count > 0 {
            self.waiting.fill(None);
            self.waiting_count = 0;
        }
        self.earliest = u64::MAX;
    }

    /// Starts the clock over at a transport step, which is due at once.
    pub fn reset(&mut self, step: u64) {
        self.frame = 0;
        self.seek(step);
    }

    /// Moves to a transport step, which is due at once, and drops every note that
    /// waits, including what the step played last pushed into the step after it. The
    /// frames counted stay as they are.
    pub fn seek(&mut self, step: u64) {
        self.step = step;
        self.phase = 1.0;
        self.drop_waiting();
    }

    /// The transport step last played, or the one playing starts from.
    pub const fn step(&self) -> u64 {
        self.step
    }

    /// Where the transport is: the step last played, and how far through it the
    /// clock is while it runs, short of the next step.
    pub fn position(&self, playing: bool) -> (u64, f64) {
        let within = if playing && self.phase < 1.0 {
            self.phase.clamp(0.0, 0.9999)
        } else {
            0.0
        };
        (self.step, within)
    }

    /// Whether the next step is due.
    pub fn is_step_due(&self) -> bool {
        self.phase + DUE >= 1.0
    }

    /// Takes the step that is due as begun, keeping how far past its start the
    /// clock already is.
    pub fn begin_step(&mut self) {
        self.phase = (self.phase - 1.0).max(0.0);
    }

    /// How many of the next `most` frames can be rendered before a waiting note
    /// starts: at least one.
    pub fn frames_before_waiting(&self, most: NonZeroUsize) -> NonZeroUsize {
        if self.waiting_count == 0 || self.earliest == u64::MAX {
            return most;
        }
        let frames = self.earliest.saturating_sub(self.frame);
        let frames = usize::try_from(frames).unwrap_or(usize::MAX);
        NonZeroUsize::new(frames).map_or(NonZeroUsize::MIN, |frames| frames.min(most))
    }

    /// Runs the clock for up to `most` frames, stopping on the frame the next step
    /// falls due, and says how many it ran. Counting frame by frame keeps each step
    /// on the same frame however the frames are divided into blocks.
    pub fn advance(
        &mut self,
        most: NonZeroUsize,
        step_seconds: f64,
        sample_rate: f64,
    ) -> NonZeroUsize {
        let per_frame = 1.0 / step_frames(step_seconds, sample_rate);
        let mut ran = NonZeroUsize::MIN;
        loop {
            self.frame += 1;
            self.phase += per_frame;
            if ran >= most || self.is_step_due() {
                return ran;
            }
            ran = ran.saturating_add(1);
        }
    }

    /// Plays a transport step of a score: what the step played before pushed into
    /// this one starts here, the notes that start with the step are handed to `play`
    /// at once, and the others wait for their frames, in this step or the next. Says
    /// how many notes were lost because too many waited.
    pub fn play_step(
        &mut self,
        score: &Score,
        step: u64,
        step_seconds: f64,
        sample_rate: f64,
        mut play: impl FnMut(Played<'_>),
    ) -> u32 {
        self.step = step;
        let step_frames = step_frames(step_seconds, sample_rate);
        self.carry(step_frames);
        self.play_due(score.sound(), &mut play);
        let mut turns = [0_u32; MAX_RACKS];
        let mut lost = 0_u32;
        for event in score.events_at(step) {
            let slot = event.rack();
            let (Some(rack), Some(turns)) = (score.sound().rack(slot), turns.get_mut(slot.index()))
            else {
                continue;
            };
            let turn = *turns;
            *turns = turn.wrapping_add(1);
            let seed = mix_seed(0, step as u32)
                ^ fold_seed(rack.id().get())
                ^ turn.wrapping_mul(SECONDARY_WEYL_SALT_32);
            let locks = event.locks();
            let start = event.start().steps();
            if start <= WITH_THE_STEP {
                play(Played {
                    rack: slot,
                    lane: event.lane(),
                    tones: event.tones(),
                    locks,
                    seed,
                    position: step as f64,
                });
                continue;
            }
            let Some(free) = self.waiting.iter_mut().find(|waiting| waiting.is_none()) else {
                lost = lost.saturating_add(1);
                continue;
            };
            // One that starts in the next step waits for it to begin.
            let due = (start < 1.0).then(|| {
                let due = self.frame.saturating_add(frames_into(start, step_frames));
                self.earliest = self.earliest.min(due);
                due
            });
            *free = Some(Waiting {
                due,
                step,
                start,
                turn,
                seed,
                rack: rack.id(),
                lane: event.lane(),
                tones: *event.tones(),
                locks: Kept::of(locks),
            });
            self.waiting_count += 1;
        }
        lost
    }

    /// Gives what waits for the step after its own the frame it starts on, now that
    /// this step has begun. One that starts with the step is due at once.
    fn carry(&mut self, step_frames: f64) {
        if self.waiting_count == 0 {
            return;
        }
        let mut seen = 0;
        for waiting in self.waiting.iter_mut().flatten() {
            seen += 1;
            if waiting.due.is_none() {
                let within = waiting.start - 1.0;
                let after = match within <= WITH_THE_STEP {
                    true => 0,
                    false => frames_into(within, step_frames),
                };
                let due = self.frame.saturating_add(after);
                waiting.due = Some(due);
                self.earliest = self.earliest.min(due);
            }
            if seen == self.waiting_count {
                break;
            }
        }
    }

    /// Hands to `play` every waiting note whose frame has come, in the order they
    /// start: by frame, then by place on the transport, then by the place of the rack
    /// in `sound`, then in the order they are written. A note whose rack `sound` no
    /// longer has is dropped.
    pub fn play_due(&mut self, sound: &Sound, mut play: impl FnMut(Played<'_>)) {
        if self.waiting_count == 0 || self.frame < self.earliest {
            return;
        }
        let mut due = [0usize; MOST_WAITING];
        let mut due_count = 0usize;
        let mut next = u64::MAX;
        let mut seen = 0usize;
        for (index, waiting) in self.waiting.iter().enumerate() {
            let Some(waiting) = waiting else {
                continue;
            };
            seen += 1;
            match waiting.due {
                Some(due_at) if due_at <= self.frame => {
                    due[due_count] = index;
                    due_count += 1;
                }
                Some(due_at) => next = next.min(due_at),
                None => {}
            }
            if seen == self.waiting_count {
                break;
            }
        }
        let due = &mut due[..due_count];
        let place = |rack: RackId| sound.slot_of(rack).map_or(usize::MAX, |slot| slot.index());
        let waiting = &self.waiting;
        due.sort_unstable_by(|&a, &b| {
            let (Some(a), Some(b)) = (&waiting[a], &waiting[b]) else {
                return std::cmp::Ordering::Equal;
            };
            let frames = a.due.cmp(&b.due);
            let places = a.position().total_cmp(&b.position());
            let racks = place(a.rack).cmp(&place(b.rack));
            frames.then(places).then(racks).then(a.turn.cmp(&b.turn))
        });
        for &index in due.iter() {
            let Some(waiting) = self.waiting[index].take() else {
                continue;
            };
            self.waiting_count = self.waiting_count.saturating_sub(1);
            let Some(rack) = sound.slot_of(waiting.rack) else {
                continue;
            };
            play(Played {
                rack,
                lane: waiting.lane,
                tones: &waiting.tones,
                locks: waiting.locks(),
                seed: waiting.seed,
                position: waiting.position(),
            });
        }
        self.earliest = if self.waiting_count == 0 {
            u64::MAX
        } else {
            next
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap_probe::assert_no_heap_operations;
    use crate::voices::fixture::{
        kit, lock, rack, racks, short_zone, slot, song, sound, tones, write, KICK, KIT, LEAD, RATE,
    };
    use cadence_music::note::{Lateness, Offset};
    use cadence_playback::score::Start;
    use cadence_sound::instrument::{Instrument, RackParam};

    /// A step at 120 beats a minute, which at 48 kHz is 6000 frames.
    const STEP: f64 = 0.125;
    const STEP_FRAMES: usize = 6_000;

    /// So many frames, which are more than none.
    fn frames(frames: usize) -> NonZeroUsize {
        NonZeroUsize::new(frames).expect("more than no frames")
    }

    /// A note as the clock handed it over: the place of its rack, where on the
    /// transport it starts, its seed, its first pitch and how many locks it has.
    type Handed = (usize, f64, u32, u8, usize);

    fn handed(played: Played<'_>) -> Handed {
        (
            played.rack.index(),
            played.position,
            played.seed,
            played.tones.lead().pitch.get(),
            played.locks.len(),
        )
    }

    /// Runs the clock until the next step is due, and says how many frames that was.
    fn to_next_step(clock: &mut Scheduler, at_most: usize) -> usize {
        let mut frames = 0;
        while !clock.is_step_due() {
            frames += clock.advance(self::frames(at_most), STEP, RATE).get();
        }
        frames
    }

    /// Runs the clock so many frames, and hands over what falls due on the way.
    fn run(clock: &mut Scheduler, score: &Score, frames: usize) -> Vec<Handed> {
        let mut due = Vec::new();
        for _ in 0..frames {
            clock.advance(NonZeroUsize::MIN, STEP, RATE);
            clock.play_due(score.sound(), |played| due.push(handed(played)));
        }
        due
    }

    #[test]
    fn a_step_is_due_at_once_and_the_next_a_step_later_however_the_frames_are_divided() {
        let mut by_block = [0usize; 3];
        for (frames, at_most) in by_block.iter_mut().zip([1, 7, 64]) {
            let mut clock = Scheduler::new();
            clock.reset(4);
            assert!(clock.is_step_due());
            assert_eq!((clock.step(), clock.position(true)), (4, (4, 0.0)));
            for _ in 0..5 {
                clock.begin_step();
                assert!(!clock.is_step_due());
                *frames += to_next_step(&mut clock, at_most);
            }
        }
        assert_eq!(by_block, [5 * STEP_FRAMES; 3]);

        // Partway through a step the transport is partway to the next, while it runs.
        let mut clock = Scheduler::new();
        clock.reset(0);
        clock.begin_step();
        clock.advance(frames(STEP_FRAMES / 4), STEP, RATE);
        let (step, within) = clock.position(true);
        assert_eq!(step, 0);
        assert!((within - 0.25).abs() < 1e-9);
        assert_eq!(clock.position(false), (0, 0.0));
    }

    #[test]
    fn notes_on_the_step_are_played_at_once_and_the_others_wait_for_their_frames() {
        let mut written = song(sound(racks(), 4));
        write(&mut written, 1, LEAD, 0.0, &[60]);
        write(&mut written, 1, LEAD, 0.5, &[64]);
        write(&mut written, 1, KIT, 0.25, &[KICK]);
        let score = written.finish().unwrap();
        let (lead, kit) = (slot(&score, LEAD).index(), slot(&score, KIT).index());

        let mut clock = Scheduler::new();
        clock.reset(1);
        clock.begin_step();
        let mut at_once = Vec::new();
        let lost = clock.play_step(&score, 1, STEP, RATE, |played| at_once.push(handed(played)));
        assert_eq!(lost, 0);
        assert_eq!(at_once.len(), 1);
        assert_eq!((at_once[0].0, at_once[0].1, at_once[0].3), (lead, 1.0, 60));
        assert_eq!(clock.frames_before_waiting(frames(64)).get(), 64);

        // A quarter of the way in, the kick; halfway, the lead's second note.
        let quarter = STEP_FRAMES / 4;
        assert_eq!(run(&mut clock, &score, quarter - 1), []);
        assert_eq!(clock.frames_before_waiting(frames(64)).get(), 1);
        let kicked = run(&mut clock, &score, 1);
        assert_eq!(kicked.len(), 1);
        assert_eq!((kicked[0].0, kicked[0].1, kicked[0].3), (kit, 1.25, KICK));

        assert_eq!(run(&mut clock, &score, quarter - 10), []);
        assert_eq!(clock.frames_before_waiting(frames(64)).get(), 10);
        assert_eq!(clock.frames_before_waiting(frames(4)).get(), 4);
        let second = run(&mut clock, &score, 10);
        assert_eq!((second[0].0, second[0].1, second[0].3), (lead, 1.5, 64));
        assert_eq!(clock.frames_before_waiting(frames(64)).get(), 64);

        // A step the score has nothing at, or does not cover, plays nothing.
        assert_eq!(
            clock.play_step(&score, 2, STEP, RATE, |_| unreachable!()),
            0
        );
        assert_eq!(clock.step(), 2);
    }

    #[test]
    fn each_note_has_a_seed_of_its_own_that_is_the_same_each_time_round() {
        let mut written = song(sound(racks(), 4));
        for slot in [0, 1] {
            write(&mut written, slot, LEAD, 0.0, &[60]);
            write(&mut written, slot, LEAD, 0.0, &[64]);
            write(&mut written, slot, KIT, 0.0, &[KICK]);
        }
        let score = written.finish().unwrap();
        let seeds = |step: u64| {
            let mut seeds = Vec::new();
            let mut clock = Scheduler::new();
            clock.play_step(&score, step, STEP, RATE, |played| seeds.push(played.seed));
            seeds
        };
        let (first, second) = (seeds(0), seeds(1));
        let mut all: Vec<u32> = first.iter().chain(&second).copied().collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 6);
        assert_eq!(first, seeds(0));
        // The song comes round: step 4 is step 0 again, and is seeded as step 4.
        assert_ne!(first, seeds(4));
    }

    #[test]
    fn a_note_as_late_as_a_note_is_put_still_starts_before_the_next_step() {
        let mut written = song(sound(racks(), 4));
        let latest = Start::on_time(Offset::LATEST);
        let late = written.play(0, LEAD, None, latest, tones(&[60]), &[]);
        late.unwrap();
        // So early that its frame would be the step's own, it starts a frame after.
        let soonest = Start::on_time(Offset::new(0.00011).unwrap());
        let soon = written.play(0, KIT, None, soonest, tones(&[KICK]), &[]);
        soon.unwrap();
        let score = written.finish().unwrap();

        // At 16 kHz a step is 2000 frames: the late note's place rounds to the next
        // step's first frame, and the early note's to the step's own.
        let (rate, step_frames) = (16_000.0, 2_000);
        let mut clock = Scheduler::new();
        clock.reset(0);
        clock.begin_step();
        let lost = clock.play_step(&score, 0, STEP, rate, |_| unreachable!());
        assert_eq!(lost, 0);
        // Neither starts on the step's own frame.
        clock.play_due(score.sound(), |_| unreachable!());
        let mut starts = Vec::new();
        let mut frame = 0;
        while !clock.is_step_due() {
            frame += 1;
            clock.advance(NonZeroUsize::MIN, STEP, rate);
            clock.play_due(score.sound(), |played| {
                starts.push((frame, handed(played).3))
            });
        }
        assert_eq!(frame, step_frames);
        assert_eq!(starts, [(1, KICK), (step_frames - 1, 60)]);
    }

    #[test]
    fn a_note_pushed_past_its_step_starts_in_the_next_as_far_in_as_that_step_lasts() {
        let mut written = song(sound(racks(), 4));
        let played = |within: f32| {
            let offset = Offset::new(within).unwrap();
            Start::played(offset, Lateness::clamped(0.4))
        };
        for (start, note) in [(played(0.85), 64), (played(0.6), 60)] {
            let late = written.play(0, LEAD, None, start, tones(&[note]), &[]);
            late.unwrap();
        }
        let score = written.finish().unwrap();
        let mut clock = Scheduler::new();
        clock.reset(0);
        clock.begin_step();
        clock.play_step(&score, 0, STEP, RATE, |_| unreachable!());
        // Neither starts in the step it is written on.
        assert_eq!(clock.frames_before_waiting(frames(64)).get(), 64);
        while !clock.is_step_due() {
            clock.advance(NonZeroUsize::MIN, STEP, RATE);
            clock.play_due(score.sound(), |_| unreachable!());
        }

        // The next step lasts twice as long. What the feel pushed to its very start
        // starts with it, and the other a quarter of the way into it.
        clock.begin_step();
        let mut at_once = Vec::new();
        let slower = 2.0 * STEP;
        clock.play_step(&score, 1, slower, RATE, |played| {
            at_once.push(handed(played))
        });
        let at_once: Vec<_> = at_once.iter().map(|note| (note.1, note.3)).collect();
        assert_eq!(at_once, [(1.0, 60)]);
        let quarter = 2 * STEP_FRAMES / 4;
        let mut due = Vec::new();
        for _ in 0..quarter {
            clock.advance(NonZeroUsize::MIN, slower, RATE);
            clock.play_due(score.sound(), |played| due.push(handed(played)));
        }
        let due: Vec<_> = due.iter().map(|note| (note.1, note.3)).collect();
        assert_eq!(due, [(1.25, 64)]);
        assert!(clock.frame >= quarter as u64);
    }

    #[test]
    fn notes_due_together_start_in_the_order_of_the_racks_as_they_now_stand() {
        let mut written = song(sound(racks(), 4));
        write(&mut written, 0, KIT, 0.5, &[KICK]);
        write(&mut written, 0, LEAD, 0.5, &[60]);
        write(&mut written, 0, LEAD, 0.5, &[64]);
        write(&mut written, 0, KIT, 0.25, &[KICK]);
        let score = written.finish().unwrap();
        let waiting = || {
            let mut clock = Scheduler::new();
            clock.reset(0);
            clock.begin_step();
            clock.play_step(&score, 0, STEP, RATE, |_| unreachable!());
            clock
        };
        let pitches = |due: Vec<Handed>| due.iter().map(|note| note.3).collect::<Vec<_>>();

        // All at once: the earlier in the step first, then rack by rack, then as
        // written.
        let mut clock = waiting();
        let all = run(&mut clock, &score, STEP_FRAMES / 2);
        assert_eq!(pitches(all), [KICK, 60, 64, KICK]);

        // The racks are put the other way round before the notes start.
        let turned = vec![
            rack(KIT, "Kit", kit()),
            rack(LEAD, "Lead", Instrument::of(short_zone())),
        ];
        let turned = song(sound(turned, 4)).finish().unwrap();
        let mut clock = waiting();
        let all = run(&mut clock, &turned, STEP_FRAMES / 2);
        assert_eq!(pitches(all.clone()), [KICK, KICK, 60, 64]);
        assert_eq!(all[1].0, slot(&turned, KIT).index());

        // The lead is taken away: its notes are dropped.
        let kit_alone = song(sound(vec![rack(KIT, "Kit", kit())], 4));
        let kit_alone = kit_alone.finish().unwrap();
        let mut clock = waiting();
        let all = run(&mut clock, &kit_alone, STEP_FRAMES / 2);
        assert_eq!(pitches(all), [KICK, KICK]);
        assert_eq!(clock.frames_before_waiting(frames(64)).get(), 64);
    }

    #[test]
    fn a_waiting_note_keeps_its_locks_and_moving_the_transport_drops_it() {
        let locks = [lock(RackParam::Gain, -6.0), lock(RackParam::Cutoff, 800.0)];
        let mut written = song(sound(racks(), 4));
        let half = Start::on_time(Offset::new(0.5).unwrap());
        let locked = written.play(0, LEAD, None, half, tones(&[60]), &locks);
        locked.unwrap();
        let score = written.finish().unwrap();

        let mut clock = Scheduler::new();
        clock.reset(0);
        clock.begin_step();
        clock.play_step(&score, 0, STEP, RATE, |_| unreachable!());
        clock.advance(frames(STEP_FRAMES / 2), STEP, RATE);
        let mut kept = Vec::new();
        clock.play_due(score.sound(), |played| kept.extend_from_slice(played.locks));
        assert_eq!(kept, locks);

        clock.play_step(&score, 0, STEP, RATE, |_| unreachable!());
        clock.seek(2);
        assert!(clock.is_step_due());
        assert_eq!(
            (clock.step(), clock.frames_before_waiting(frames(64)).get()),
            (2, 64)
        );
        assert_eq!(run(&mut clock, &score, STEP_FRAMES), []);
    }

    #[test]
    fn notes_past_what_can_wait_are_lost_and_counted() {
        let mut written = song(sound(racks(), 4));
        for _ in 0..MOST_WAITING + 44 {
            write(&mut written, 0, LEAD, 0.5, &[60]);
        }
        let score = written.finish().unwrap();
        let mut clock = Scheduler::new();
        clock.reset(0);
        clock.begin_step();
        assert_eq!(
            clock.play_step(&score, 0, STEP, RATE, |_| unreachable!()),
            44
        );
        let due = run(&mut clock, &score, STEP_FRAMES / 2);
        assert_eq!(due.len(), MOST_WAITING);
        // They start in the order they were written.
        let mut seeds: Vec<u32> = due.iter().map(|note| note.2).collect();
        seeds.dedup();
        assert_eq!(seeds.len(), MOST_WAITING);
    }

    #[test]
    fn the_clock_runs_without_the_heap() {
        let mut written = song(sound(racks(), 4));
        let pushed = Start::played(Offset::new(0.75).unwrap(), Lateness::clamped(0.25));
        for slot in 0..4 {
            write(&mut written, slot, LEAD, 0.0, &[60, 64]);
            write(&mut written, slot, LEAD, 0.5, &[67]);
            write(&mut written, slot, KIT, 0.75, &[KICK]);
            let late = written.play(slot, KIT, None, pushed, tones(&[KICK]), &[]);
            late.unwrap();
        }
        let score = written.finish().unwrap();
        let mut clock = Scheduler::new();
        let mut played = 0usize;
        assert_no_heap_operations(|| {
            clock.reset(0);
            for step in 0..8 {
                clock.begin_step();
                clock.play_step(&score, step, STEP, RATE, |_| played += 1);
                while !clock.is_step_due() {
                    let most = clock.frames_before_waiting(frames(64));
                    clock.advance(most, STEP, RATE);
                    clock.play_due(score.sound(), |_| played += 1);
                }
            }
            clock.seek(0);
            clock.drop_waiting();
        });
        // What the last step pushes past its end waits for a step that is not played.
        assert_eq!(played, 8 * 4 - 1);
    }
}
