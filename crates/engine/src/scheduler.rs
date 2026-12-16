//! The step clock of a playing score, and the notes that start partway into a step or
//! in the step after their own.
//!
//! A step's length in frames is settled when it begins: the frames a step lasts at its
//! tempo, with what the steps before it left over, to the nearest whole frame, and what
//! is left over of that carried on to the next step. Each note of the step is given its
//! frame against that same length, the frame nearest where it falls in the step and no
//! later than the step's last, so every note of a step starts before the step after it
//! begins, under any run of tempi. One the step pushes into the next is given its frame
//! there when that step begins, in the same way.
//!
//! What waits is bounded by what a score holds: a step has no more than [`MOST_LATE`]
//! events that start after it begins (`Builder::play` refuses one more), and those of
//! them it pushes into the next step are done when that step is. So what waits, the
//! late events of the step playing and those the step before pushed into it, is no
//! more than twice that, which is the room kept for it, and nothing is dropped for
//! want of room. Putting a note in, and taking it out when it is due, each cost no
//! more than the logarithm of what waits, so the most a step costs the clock is that
//! for twice [`MOST_LATE`] notes, besides handing over the notes that start with it.
//!
//! [`MOST_LATE`]: cadence_playback::score::MOST_LATE

use crate::voices::Played;
use cadence_dsp::finite::sanitize_clamp;
use cadence_dsp::noise::{fold_seed, mix_seed, SECONDARY_WEYL_SALT_32};
use cadence_id::{LaneId, RackId};
use cadence_playback::score::{Event, Lock, Score, Sounded, MOST_LATE};
use cadence_playback::sound::{Slot, Sound};
use cadence_sound::control::MAX_NOTE_CONTROLS;
use cadence_sound::mixer::MAX_RACKS;
use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;
use std::num::NonZeroUsize;

/// How many notes wait at most for their frames: the late events of the step playing,
/// and those the step before pushed into it.
const MOST_WAITING: usize = 2 * MOST_LATE;

// Where a waiting note is held is counted in a `u16`.
const _: () = assert!(MOST_WAITING <= 1 << 16);

/// How many frames a step lasts at its tempo: from one to as many as a `u32` counts.
fn step_frames(step_seconds: f64, sample_rate: f64) -> f64 {
    sanitize_clamp(step_seconds * sample_rate, 1.0, f64::from(u32::MAX), 1.0)
}

/// The frame of a step `length` frames long that something `within` of the way into it
/// starts on: the nearest, and no later than the step's last.
fn frames_into(within: f32, length: u64) -> u64 {
    // A share of a step is nought or more, and a step lasts no more than a `u32`
    // counts, so the nearest frame is a whole number a `u64` holds.
    let nearest = (f64::from(within) * length as f64).round() as u64;
    nearest.min(length.saturating_sub(1))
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
        let mut kept = [first; MAX_NOTE_CONTROLS];
        let mut len = 0;
        for (kept, lock) in kept.iter_mut().zip(locks) {
            *kept = *lock;
            len += 1;
        }
        Some(Self { locks: kept, len })
    }
}

/// A note that starts partway into its step, or in the step after it, waiting for its
/// frame.
#[derive(Clone, Copy)]
struct Waiting {
    /// The transport step it is written on.
    step: u64,
    /// When it starts, past the start of the step it is written on, in steps.
    start: f32,
    /// How far it starts into the step it starts in, in steps: past the start of its
    /// own step, or of the next for one its step pushes into the next.
    within: f32,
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
        let kept = self.locks.as_ref();
        kept.and_then(|kept| kept.locks.get(..kept.len))
            .unwrap_or(&[])
    }

    /// Where on the transport it starts, in steps.
    fn position(&self) -> f64 {
        self.step as f64 + f64::from(self.start)
    }
}

/// Where a note that is due comes among the notes due with it: by its frame, then by
/// where it falls in the step, the one written on the earlier step first, then by the
/// place of its rack as the racks stand when it starts, then in the order its rack's
/// notes are written.
#[derive(Clone, Copy)]
struct Due {
    frame: u64,
    within: f32,
    step: u64,
    /// Its rack's place among the racks of the sound it starts against: none when that
    /// sound no longer has the rack.
    rack: Option<Slot>,
    turn: u32,
    /// Where it is held.
    held: u16,
}

impl Due {
    fn order(&self, other: &Self) -> Ordering {
        let frames = self.frame.cmp(&other.frame);
        let within = self.within.total_cmp(&other.within);
        let steps = self.step.cmp(&other.step);
        let racks = self.rack.cmp(&other.rack);
        let turns = self.turn.cmp(&other.turn);
        let held = self.held.cmp(&other.held);
        frames
            .then(within)
            .then(steps)
            .then(racks)
            .then(turns)
            .then(held)
    }
}

/// The notes that wait, each in a place of its own. Made once, with room for
/// [`MOST_WAITING`] notes in each of its lists, so that nothing it does afterwards
/// asks the heap for anything: a place is taken from `free` for each note put in
/// and given back when it is taken out, so no list ever holds more than that.
struct Queue {
    held: Box<[Option<Waiting>]>,
    /// The places that hold no note.
    free: Vec<u16>,
    /// The notes given a frame in the step playing, the soonest first.
    timed: BinaryHeap<Reverse<(u64, u16)>>,
    /// The notes waiting for the next step to begin.
    pushed: Vec<u16>,
    /// The notes due, put in order: the last starts first.
    due: Vec<Due>,
}

impl Queue {
    fn new() -> Self {
        // No place is counted past `MOST_WAITING`, which a `u16` holds.
        let free = (0..MOST_WAITING).rev().map(|at| at as u16).collect();
        Self {
            held: vec![None; MOST_WAITING].into_boxed_slice(),
            free,
            timed: BinaryHeap::with_capacity(MOST_WAITING),
            pushed: Vec::with_capacity(MOST_WAITING),
            due: Vec::with_capacity(MOST_WAITING),
        }
    }

    /// Puts a note in, to start on a frame of the step playing, or with none to wait
    /// for the next step. Says whether there was room.
    #[must_use]
    fn put(&mut self, note: Waiting, frame: Option<u64>) -> bool {
        let Some(at) = self.free.pop() else {
            return false;
        };
        let Some(place) = self.held.get_mut(usize::from(at)) else {
            return false;
        };
        *place = Some(note);
        match frame {
            Some(frame) => self.timed.push(Reverse((frame, at))),
            None => self.pushed.push(at),
        }
        true
    }

    /// The frame of the step playing the soonest note starts on.
    fn soonest(&self) -> Option<u64> {
        self.timed.peek().map(|&Reverse((frame, _))| frame)
    }

    /// Gives what waited for the step that has begun, `length` frames long, its frame
    /// in it.
    fn carry(&mut self, length: u64) {
        let Self {
            held,
            pushed,
            timed,
            ..
        } = self;
        for at in pushed.drain(..) {
            if let Some(Some(note)) = held.get(usize::from(at)) {
                timed.push(Reverse((frames_into(note.within, length), at)));
            }
        }
    }

    /// Puts the notes given a frame up to `frame` in the order they start against the
    /// racks of `sound`, with any already due.
    fn gather(&mut self, frame: u64, sound: &Sound) {
        while let Some(&Reverse((due, at))) = self.timed.peek() {
            if due > frame {
                break;
            }
            self.timed.pop();
            let Some(Some(note)) = self.held.get(usize::from(at)) else {
                continue;
            };
            self.due.push(Due {
                frame: due,
                within: note.within,
                step: note.step,
                rack: sound.slot_of(note.rack),
                turn: note.turn,
                held: at,
            });
        }
        self.due.sort_unstable_by(|a, b| b.order(a));
    }

    /// Hands to `play` the notes due, in order, for as long as `first` holds of them.
    /// One whose rack is gone is dropped.
    fn start(&mut self, first: impl Fn(&Due) -> bool, play: &mut impl FnMut(Played<'_>)) {
        while let Some(due) = self.due.last().copied().filter(&first) {
            self.due.pop();
            let Some(note) = self
                .held
                .get_mut(usize::from(due.held))
                .and_then(Option::take)
            else {
                continue;
            };
            self.free.push(due.held);
            let Some(rack) = due.rack else {
                continue;
            };
            play(Played {
                rack,
                lane: note.lane,
                tones: &note.tones,
                locks: note.locks(),
                seed: note.seed,
                position: note.position(),
            });
        }
    }

    /// Drops every note.
    fn clear(&mut self) {
        let Self {
            held,
            free,
            timed,
            pushed,
            due,
        } = self;
        let timed = timed.drain().map(|Reverse((_, at))| at);
        let all = timed
            .chain(pushed.drain(..))
            .chain(due.drain(..).map(|due| due.held));
        for at in all {
            if let Some(place) = held.get_mut(usize::from(at)) {
                *place = None;
            }
            free.push(at);
        }
    }
}

/// The clock that says when each step of a score is due, and the notes of the step
/// that start after it.
///
/// Made once, with the waiting notes on the heap; nothing it does afterwards
/// allocates.
pub struct Scheduler {
    /// The transport step last played, or the one playing starts from.
    step: u64,
    /// How many frames the step playing lasts: none when the next is due at once.
    length: u64,
    /// How many frames of it the clock has run.
    into: u64,
    /// What is left over of a frame from the lengths of the steps so far, carried
    /// into the next: from minus a half to a half.
    spare: f64,
    waiting: Queue,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl Scheduler {
    pub fn new() -> Self {
        Self {
            step: 0,
            length: 0,
            into: 0,
            spare: 0.0,
            waiting: Queue::new(),
        }
    }

    /// Moves to a transport step, which is due at once, and drops every note that
    /// waits, including what the step played last pushed into the step after it. The
    /// clock starts over: the step lasts its own length from there.
    pub fn seek(&mut self, step: u64) {
        self.step = step;
        self.length = 0;
        self.into = 0;
        self.spare = 0.0;
        self.waiting.clear();
    }

    /// The transport step last played, or the one playing starts from.
    pub const fn step(&self) -> u64 {
        self.step
    }

    /// Where the transport is: the step last played, and how far through it the
    /// clock is while it runs, short of the next step.
    pub fn position(&self, playing: bool) -> (u64, f64) {
        let within = match playing && self.into < self.length {
            true => self.into as f64 / self.length as f64,
            false => 0.0,
        };
        (self.step, within)
    }

    /// Whether the next step is due.
    pub const fn is_step_due(&self) -> bool {
        self.into >= self.length
    }

    /// How many frames remain in the current step, or `None` when the next step is due.
    pub fn frames_left_in_step(&self) -> Option<NonZeroUsize> {
        let left = usize::try_from(self.length.saturating_sub(self.into)).unwrap_or(usize::MAX);
        NonZeroUsize::new(left)
    }

    /// How far through the current step the clock will be after `frames` more frames,
    /// in `0.0..=1.0`. Returns exact `1.0` when `frames` reaches or exceeds the end of
    /// the step, and `0.0` when no step is running.
    pub fn frac_after(&self, frames: usize) -> f32 {
        if self.length == 0 {
            return 0.0;
        }
        let end = self.into.saturating_add(frames as u64);
        if end >= self.length {
            1.0
        } else {
            (end as f64 / self.length as f64) as f32
        }
    }

    /// How many of the next `most` frames can be rendered before a waiting note
    /// starts: at least one.
    pub fn frames_before_waiting(&self, most: NonZeroUsize) -> NonZeroUsize {
        let Some(soonest) = self.waiting.soonest() else {
            return most;
        };
        let frames = usize::try_from(soonest.saturating_sub(self.into)).unwrap_or(usize::MAX);
        NonZeroUsize::new(frames).map_or(NonZeroUsize::MIN, |frames| frames.min(most))
    }

    /// Runs the clock for up to `most` frames, stopping on the frame the next step
    /// falls due, and says how many it ran: at least one.
    pub fn advance(&mut self, most: NonZeroUsize) -> NonZeroUsize {
        let left = usize::try_from(self.length.saturating_sub(self.into)).unwrap_or(usize::MAX);
        let ran = NonZeroUsize::new(left).map_or(NonZeroUsize::MIN, |left| left.min(most));
        // No more than the step's length, which a `u32` counts.
        self.into = self.into.saturating_add(ran.get() as u64);
        ran
    }

    /// Begins a transport step of a score and plays it: whatever of the step before
    /// has not started starts first; then what the step before pushed onto this
    /// step's first frame, the notes written on the step, and the others whose frame
    /// is the step's first, each handed to `play` in the order they start; and the
    /// others wait for their frames, in this step or the next.
    pub fn play_step(
        &mut self,
        score: &Score,
        step: u64,
        step_seconds: f64,
        sample_rate: f64,
        mut play: impl FnMut(Played<'_>),
    ) {
        let sound = score.sound();
        self.waiting.gather(u64::MAX, sound);
        self.waiting.start(|_| true, &mut play);
        self.step = step;
        // The frames a step lasts are at least one, so with what was left over they
        // round to at least one; and no more than a `u32` counts.
        let length = step_frames(step_seconds, sample_rate) + self.spare;
        let whole = length.round();
        self.spare = length - whole;
        self.length = whole as u64;
        self.into = 0;
        self.waiting.carry(self.length);
        self.waiting.gather(0, sound);
        self.waiting.start(|due| due.within == 0.0, &mut play);
        let mut turns = [0_u32; MAX_RACKS];
        for event in score.events_at(step) {
            let Some((rack, turn, seed)) = turn(sound, step, &event, &mut turns) else {
                continue;
            };
            let start = event.start().steps();
            let on_time = Played {
                rack: event.rack(),
                lane: event.lane(),
                tones: event.tones(),
                locks: event.locks(),
                seed,
                position: step as f64 + f64::from(start),
            };
            if start == 0.0 {
                play(on_time);
                continue;
            }
            let note = Waiting {
                step,
                start,
                // A start of a step or more is short of two, so less one it is exact.
                within: if start < 1.0 { start } else { start - 1.0 },
                turn,
                seed,
                rack,
                lane: event.lane(),
                tones: *event.tones(),
                locks: Kept::of(event.locks()),
            };
            let frame = (start < 1.0).then(|| frames_into(start, self.length));
            if !self.waiting.put(note, frame) {
                // There is always room, as the module's documentation says.
                play(on_time);
            }
        }
        self.waiting.gather(0, sound);
        self.waiting.start(|_| true, &mut play);
    }

    /// Hands to `play` every waiting note whose frame has come, in the order they
    /// start: by frame, then by place on the transport, then by the place of the rack
    /// in `sound`, then in the order they are written. A note whose rack `sound` no
    /// longer has is dropped.
    pub fn play_due(&mut self, sound: &Sound, mut play: impl FnMut(Played<'_>)) {
        self.waiting.gather(self.into, sound);
        self.waiting.start(|_| true, &mut play);
    }
}

/// The rack an event of a transport step plays, its turn among its rack's notes in the
/// step, counted in `turns`, and its seed. None for one whose rack the sound does not
/// have.
fn turn(
    sound: &Sound,
    step: u64,
    event: &Event<'_>,
    turns: &mut [u32],
) -> Option<(RackId, u32, u32)> {
    let slot = event.rack();
    let rack = sound.rack(slot)?.id();
    let turns = turns.get_mut(slot.index())?;
    let turn = *turns;
    *turns = turn.wrapping_add(1);
    let seed = mix_seed(0, fold_seed(step))
        ^ fold_seed(rack.get())
        ^ turn.wrapping_mul(SECONDARY_WEYL_SALT_32);
    Some((rack, turn, seed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voices::fixture::{
        kit, lock, rack, racks, short_zone, slot, song, sound, tones, write, KICK, KIT, LEAD, RATE,
    };
    use cadence_music::note::{Lateness, Offset};
    use cadence_playback::score::Start;
    use cadence_sound::instrument::{Instrument, RackParam};
    use cadence_testkit::heap_probe::assert_no_heap_operations;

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

    /// A note played late, as far into its step and as late as said.
    fn late(within: f32, by: f32) -> Start {
        Start::played(Offset::new(within).unwrap(), Lateness::clamped(by))
    }

    /// Plays transport steps of a score from the first, each lasting so many seconds,
    /// running the clock as far as the next note or step at most `at_most` frames at
    /// a time, and says on which frame, counted from the first step's, each step began
    /// and each note started.
    fn played(
        score: &Score,
        seconds: &[f64],
        rate: f64,
        at_most: usize,
    ) -> (Vec<u64>, Vec<(u64, Handed)>) {
        let mut clock = Scheduler::new();
        let (mut frame, mut begun, mut started) = (0_u64, Vec::new(), Vec::new());
        for (step, &seconds) in seconds.iter().enumerate() {
            begun.push(frame);
            clock.play_step(score, step as u64, seconds, rate, |played| {
                started.push((frame, handed(played)));
            });
            while !clock.is_step_due() {
                let most = clock.frames_before_waiting(frames(at_most));
                frame += clock.advance(most).get() as u64;
                clock.play_due(score.sound(), |played| {
                    started.push((frame, handed(played)))
                });
            }
        }
        begun.push(frame);
        (begun, started)
    }

    /// The frames each note started on, with its first pitch.
    fn pitches(started: &[(u64, Handed)]) -> Vec<(u64, u8)> {
        started
            .iter()
            .map(|(frame, note)| (*frame, note.3))
            .collect()
    }

    #[test]
    fn a_step_begins_on_the_frame_nearest_where_it_falls_however_the_frames_are_divided() {
        let score = song(sound(racks(), 4)).finish().unwrap();
        for at_most in [1, 7, 64] {
            let (begun, _) = played(&score, &[STEP; 5], RATE, at_most);
            assert_eq!(begun, [0, 6_000, 12_000, 18_000, 24_000, 30_000]);
            // Two and a half frames a step: the half comes round every second step,
            // and rounds up.
            let (begun, _) = played(&score, &[0.25; 6], 10.0, at_most);
            assert_eq!(begun, [0, 3, 5, 8, 10, 13, 15]);
            // A quarter of a frame a step: a step lasts a frame at the least.
            let (begun, _) = played(&score, &[0.25; 4], 1.0, at_most);
            assert_eq!(begun, [0, 1, 2, 3, 4]);
        }

        // Partway through a step the transport is partway to the next, while it runs.
        let mut clock = Scheduler::new();
        clock.seek(4);
        assert!(clock.is_step_due());
        assert_eq!((clock.step(), clock.position(true)), (4, (4, 0.0)));
        clock.play_step(&score, 4, STEP, RATE, |_| unreachable!());
        assert!(!clock.is_step_due());
        assert_eq!(clock.frames_left_in_step(), Some(frames(STEP_FRAMES)));
        assert_eq!(clock.frac_after(0), 0.0);
        assert_eq!(clock.frac_after(STEP_FRAMES / 4), 0.25);
        assert_eq!(clock.frac_after(STEP_FRAMES), 1.0);
        clock.advance(frames(STEP_FRAMES / 4));
        assert_eq!(clock.position(true), (4, 0.25));
        assert_eq!(clock.position(false), (4, 0.0));
        assert_eq!(
            clock.frames_left_in_step(),
            Some(frames(STEP_FRAMES * 3 / 4))
        );
        assert_eq!(clock.frac_after(0), 0.25);
        assert_eq!(clock.frac_after(STEP_FRAMES * 3 / 4), 1.0);
        assert_eq!(
            clock.advance(frames(STEP_FRAMES)).get(),
            STEP_FRAMES * 3 / 4
        );
        assert!(clock.is_step_due());
        assert_eq!(clock.frames_left_in_step(), None);
    }

    #[test]
    fn a_move_of_the_transport_starts_the_clock_over() {
        // Two and a half frames a step: the first step rounds up, and the one after it
        // lasts what is left.
        let score = song(sound(racks(), 4)).finish().unwrap();
        let lasts = |clock: &mut Scheduler, step| {
            clock.play_step(&score, step, 0.25, 10.0, |_| {});
            clock.advance(frames(64)).get()
        };
        let mut clock = Scheduler::new();
        assert_eq!((lasts(&mut clock, 0), lasts(&mut clock, 1)), (3, 2));
        // Moved after its first step, the clock begins again as from the start.
        let mut clock = Scheduler::new();
        assert_eq!(lasts(&mut clock, 0), 3);
        clock.seek(2);
        assert_eq!((lasts(&mut clock, 2), lasts(&mut clock, 3)), (3, 2));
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
        clock.seek(1);
        let mut at_once = Vec::new();
        clock.play_step(&score, 1, STEP, RATE, |played| at_once.push(handed(played)));
        assert_eq!(at_once.len(), 1);
        assert_eq!((at_once[0].0, at_once[0].1, at_once[0].3), (lead, 1.0, 60));
        let quarter = STEP_FRAMES / 4;
        assert_eq!(clock.frames_before_waiting(frames(9_000)).get(), quarter);
        assert_eq!(clock.frames_before_waiting(frames(64)).get(), 64);

        let (_, started) = played(&score, &[STEP; 3], RATE, 64);
        let started: Vec<_> = started
            .iter()
            .map(|(at, note)| (*at, note.0, note.1))
            .collect();
        let step = STEP_FRAMES as u64;
        let quarter = quarter as u64;
        assert_eq!(
            started,
            [
                (step, lead, 1.0),
                (step + quarter, kit, 1.25),
                (step + 2 * quarter, lead, 1.5)
            ]
        );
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
        // The song comes round: step 4 is step 0 again, and is seeded as step 4, and
        // the step as many steps on as 32 bits count is seeded as itself too.
        assert_ne!(first, seeds(4));
        assert_ne!(seeds(4), seeds(4 + (1 << 32)));
    }

    #[test]
    fn a_note_starts_on_the_frame_nearest_where_it_falls_and_no_later_than_its_steps_last() {
        let mut written = song(sound(racks(), 4));
        for (within, pitch) in [
            (0.0002, 61),
            (0.0003, 62),
            (0.300_12, 63),
            (0.3003, 64),
            (Offset::LATEST.get(), 65),
        ] {
            write(&mut written, 0, LEAD, within, &[pitch]);
        }
        let score = written.finish().unwrap();
        // At 16 kHz a step is 2000 frames. The first note is nearest the step's own
        // frame and starts with it; the next is nearest the frame after. The latest
        // is nearest the next step's first frame, and starts on this step's last.
        let (begun, started) = played(&score, &[STEP; 2], 16_000.0, 64);
        assert_eq!(begun[1], 2_000);
        assert_eq!(
            pitches(&started),
            [(0, 61), (1, 62), (600, 63), (601, 64), (1_999, 65)]
        );
    }

    #[test]
    fn a_note_pushed_past_its_step_starts_in_the_next_as_far_in_as_that_step_lasts() {
        let mut written = song(sound(racks(), 4));
        let pushed = [(late(0.85, 0.4), 64), (late(0.6, 0.4), 60)];
        for (start, note) in pushed {
            let late = written.play(0, LEAD, None, start, tones(&[note]), &[]);
            late.unwrap();
        }
        let score = written.finish().unwrap();
        // The next step lasts twice as long. What the feel pushed to its very start
        // starts with it, and the other a quarter of the way into it.
        let (begun, started) = played(&score, &[STEP, 2.0 * STEP], RATE, 64);
        let next = begun[1];
        assert_eq!(next, STEP_FRAMES as u64);
        let started: Vec<_> = started
            .iter()
            .map(|(at, note)| (*at, note.1, note.3))
            .collect();
        let quarter = 2 * STEP_FRAMES as u64 / 4;
        assert_eq!(started, [(next, 1.0, 60), (next + quarter, 1.25, 64)]);
    }

    /// The beats a minute of a step, as seconds.
    fn seconds(bpm: f64) -> f64 {
        15.0 / bpm
    }

    #[test]
    fn a_note_at_the_end_of_a_slow_step_after_a_fast_one_starts_before_the_next_step() {
        let mut written = song(sound(racks(), 4));
        let latest = Start::played(Offset::LATEST, Lateness::MOST);
        for slot in 0..3 {
            written
                .play(slot, LEAD, None, latest, tones(&[60]), &[])
                .unwrap();
            write(&mut written, slot, KIT, Offset::LATEST.get(), &[KICK]);
        }
        let score = written.finish().unwrap();
        let tempi = [299.7, 21.3, 299.7, 21.3].map(seconds);
        let (begun, started) = played(&score, &tempi, 48_000.0, 64);
        let mut kicks = started.iter().filter(|(_, note)| note.3 == KICK);
        let mut pushed = started.iter().filter(|(_, note)| note.3 == 60);
        for step in 0..3 {
            let &(kick, _) = kicks.next().unwrap();
            assert_eq!(kick, begun[step + 1] - 1, "the kick of step {step}");
        }
        for step in 1..3 {
            let &(note, _) = pushed.next().unwrap();
            assert!(
                (begun[step]..begun[step + 1]).contains(&note),
                "the note pushed into step {step}"
            );
        }
    }

    /// A number from 0 up to `below`, the next of a run that `state` keeps.
    fn draw(state: &mut u64, below: u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state % below
    }

    #[test]
    fn every_note_starts_on_its_frame_of_the_step_it_starts_in_under_any_run_of_tempi() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..60 {
            let steps = 6;
            let rate =
                [8_000.0, 22_050.0, 44_100.0, 48_000.0, 96_000.0][draw(&mut state, 5) as usize];
            let mut written = song(sound(racks(), steps));
            let mut notes = Vec::new();
            for slot in 0..steps {
                for _ in 0..draw(&mut state, 6) {
                    let within = draw(&mut state, 1 << 24) as f32 / (1 << 24) as f32;
                    let by = match draw(&mut state, 3) {
                        0 => 0.0,
                        1 => 1.0,
                        _ => draw(&mut state, 1_000) as f32 / 1_000.0,
                    };
                    let start = late(within, by);
                    let pitch = (notes.len() % 100) as u8;
                    written
                        .play(slot, LEAD, None, start, tones(&[pitch]), &[])
                        .unwrap();
                    notes.push((slot, start.steps(), pitch));
                }
            }
            let score = written.finish().unwrap();
            let tempi: Vec<f64> = (0..steps)
                .map(|_| seconds(20.0 + draw(&mut state, 28_001) as f64 / 100.0))
                .collect();
            let (begun, started) = played(&score, &tempi, rate, 4_096);

            // Each step begins on the frame nearest where it falls.
            let mut falls = 0.0;
            for (step, &seconds) in tempi.iter().enumerate() {
                falls += seconds * rate;
                let begins = begun[step + 1] as f64;
                assert!(
                    (begins - falls).abs() <= 0.5 + 1e-6,
                    "step {step} of {tempi:?}"
                );
            }
            // Each note on the frame of its step nearest where it falls there, and no
            // later than that step's last. What the last step pushes past its end is
            // not played.
            for &(slot, start, pitch) in &notes {
                let (step, within) = match start < 1.0 {
                    true => (slot, start),
                    false => (slot + 1, start - 1.0),
                };
                let note = started.iter().find(|(_, note)| note.3 == pitch);
                if step == steps {
                    assert_eq!(note, None);
                    continue;
                }
                let (from, to) = (begun[step], begun[step + 1]);
                let nearest = (f64::from(within) * (to - from) as f64).round() as u64;
                let frame = from + nearest.min(to - from - 1);
                assert_eq!(note.map(|note| note.0), Some(frame), "{start} at {slot}");
            }
        }
    }

    #[test]
    fn notes_due_on_one_frame_start_by_where_they_fall_then_by_rack_then_as_written() {
        let mut written = song(sound(racks(), 4));
        // At 16 kHz, each pair falls on one frame.
        write(&mut written, 0, LEAD, 0.300_05, &[60]);
        write(&mut written, 0, KIT, 0.3, &[KICK]);
        write(&mut written, 0, KIT, 0.6, &[KICK]);
        write(&mut written, 0, LEAD, 0.6, &[62]);
        write(&mut written, 0, LEAD, 0.6, &[64]);
        let score = written.finish().unwrap();
        let (_, started) = played(&score, &[STEP; 2], 16_000.0, 64);
        assert_eq!(
            pitches(&started),
            [
                (600, KICK),
                (600, 60),
                (1_200, 62),
                (1_200, 64),
                (1_200, KICK)
            ]
        );
    }

    #[test]
    fn notes_due_at_one_place_in_a_step_start_the_one_written_on_the_earlier_step_first() {
        // The kit's note is pushed a quarter into the next step, where the lead's is
        // written: the kit's starts first, though the lead's rack comes before it.
        let mut written = song(sound(racks(), 4));
        let pushed = late(0.8, 0.45);
        assert_eq!(pushed.steps(), 1.25);
        let kick = tones(&[KICK]);
        written.play(0, KIT, None, pushed, kick, &[]).unwrap();
        write(&mut written, 1, LEAD, 0.25, &[60]);
        write(&mut written, 1, KIT, 0.25, &[KICK + 1]);
        let score = written.finish().unwrap();
        let (begun, started) = played(&score, &[STEP; 2], RATE, 64);
        let at = begun[1] + STEP_FRAMES as u64 / 4;
        assert_eq!(pitches(&started), [(at, KICK), (at, 60), (at, KICK + 1)]);
    }

    #[test]
    fn on_a_steps_first_frame_what_the_step_before_pushed_to_it_starts_first() {
        let mut written = song(sound(racks(), 4));
        let pushed = |score: &mut cadence_playback::score::Builder, start, pitch| {
            score
                .play(0, KIT, None, start, tones(&[pitch]), &[])
                .unwrap();
        };
        // Pushed to the very start of the next step, and just after it.
        pushed(&mut written, late(0.55, 0.45), 40);
        pushed(&mut written, late(0.5501, 0.45), 41);
        write(&mut written, 1, LEAD, 0.0002, &[62]);
        write(&mut written, 1, LEAD, 0.0, &[60]);
        let score = written.finish().unwrap();
        let (begun, started) = played(&score, &[STEP; 2], 16_000.0, 64);
        let next = begun[1];
        assert_eq!(late(0.55, 0.45).steps(), 1.0);
        assert_eq!(
            pitches(&started),
            [(next, 40), (next, 60), (next, 41), (next, 62)]
        );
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
            clock.play_step(&score, 0, STEP, RATE, |_| unreachable!());
            clock
        };
        let run = |clock: &mut Scheduler, sound: &Sound| {
            let mut due = Vec::new();
            for _ in 0..STEP_FRAMES / 2 {
                clock.advance(NonZeroUsize::MIN);
                clock.play_due(sound, |played| due.push(handed(played)));
            }
            due
        };
        let pitches = |due: &[Handed]| due.iter().map(|note| note.3).collect::<Vec<_>>();

        // All at once: the earlier in the step first, then rack by rack, then as
        // written.
        let all = run(&mut waiting(), score.sound());
        assert_eq!(pitches(&all), [KICK, 60, 64, KICK]);

        // The racks are put the other way round before the notes start.
        let turned = vec![
            rack(KIT, "Kit", kit()),
            rack(LEAD, "Lead", Instrument::of(short_zone())),
        ];
        let turned = sound(turned, 4);
        let all = run(&mut waiting(), &turned);
        assert_eq!(pitches(&all), [KICK, KICK, 60, 64]);
        assert_eq!(all[1].0, turned.slot_of(KIT).unwrap().index());

        // The lead is taken away: its notes are dropped.
        let kit_alone = sound(vec![rack(KIT, "Kit", kit())], 4);
        let mut clock = waiting();
        let all = run(&mut clock, &kit_alone);
        assert_eq!(pitches(&all), [KICK, KICK]);
        assert_eq!(clock.frames_before_waiting(frames(64)).get(), 64);
    }

    #[test]
    fn a_waiting_note_keeps_its_locks_and_moving_the_transport_drops_it() {
        let locks = [lock(RackParam::Gain, -6.0), lock(RackParam::Cutoff, 800.0)];
        let mut written = song(sound(racks(), 4));
        let half = Start::on_time(Offset::new(0.5).unwrap());
        let locked = written.play(0, LEAD, None, half, tones(&[60]), &locks);
        locked.unwrap();
        written
            .play(0, LEAD, None, late(0.8, 0.45), tones(&[62]), &[])
            .unwrap();
        let score = written.finish().unwrap();

        let mut clock = Scheduler::new();
        clock.play_step(&score, 0, STEP, RATE, |_| unreachable!());
        clock.advance(frames(STEP_FRAMES / 2));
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
        let mut after = Vec::new();
        clock.play_step(&score, 2, STEP, RATE, |played| after.push(handed(played)));
        clock.advance(frames(STEP_FRAMES));
        clock.play_due(score.sound(), |played| after.push(handed(played)));
        assert_eq!(after, []);
    }

    #[test]
    fn what_a_step_starts_late_and_what_the_step_before_pushed_into_it_all_wait_and_start() {
        let mut written = song(sound(racks(), 4));
        for _ in 0..MOST_LATE {
            written
                .play(0, LEAD, None, late(0.8, 0.45), tones(&[60]), &[])
                .unwrap();
            write(&mut written, 1, KIT, 0.5, &[KICK]);
        }
        write(&mut written, 1, LEAD, 0.0, &[62]);
        let score = written.finish().unwrap();
        let mut clock = Scheduler::new();
        let mut frame = 0_usize;
        let (mut starts, mut first) = ([0_usize; 3], [usize::MAX; 3]);
        let mut start = |played: Played<'_>, frame: usize| {
            let pitch = played.tones.lead().pitch.get();
            let which = [60, 62, KICK].iter().position(|&one| one == pitch);
            let which = which.unwrap_or(0);
            starts[which] += 1;
            first[which] = first[which].min(frame);
        };
        assert_no_heap_operations(|| {
            for step in 0..3 {
                clock.play_step(&score, step, STEP, RATE, |played| start(played, frame));
                while !clock.is_step_due() {
                    let most = clock.frames_before_waiting(frames(64));
                    frame += clock.advance(most).get();
                    clock.play_due(score.sound(), |played| start(played, frame));
                }
            }
        });
        assert_eq!(starts, [MOST_LATE, 1, MOST_LATE]);
        let quarter = STEP_FRAMES / 4;
        assert_eq!(
            first,
            [
                STEP_FRAMES + quarter,
                STEP_FRAMES,
                STEP_FRAMES + 2 * quarter
            ]
        );
    }
}
