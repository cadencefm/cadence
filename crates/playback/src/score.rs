//! The compiled score: what sounds at each step, and the sound it is played with.
//!
//! A score is made through a [`Builder`], which refuses what could not be played, so a
//! score that exists is whole: every event plays a rack that has an instrument, every
//! lock is one that instrument takes, and every lane is as long as the score.

use crate::sound::{Slot, Sound};
use cadence_dsp::finite::sanitize_unit;
use cadence_dsp::tempo::Bpm;
use cadence_id::{LaneId, RackId};
use cadence_music::note::{Lateness, Offset, Tones};
use cadence_music::tempo::MAX_SONG_STEPS;
use cadence_music::time::EndRule;
use cadence_notation::note::MidiNote;
use cadence_sound::control::{Control, Undrivable, MAX_NOTE_CONTROLS};
use std::collections::{BTreeSet, HashMap};

/// The tones of an event as they sound: each pitch the note its key gave it.
pub type Sounded = Tones<MidiNote>;

/// The most events of one step a score holds that start after the step begins. Whoever
/// plays a score keeps those waiting for their frames, with those the step before
/// pushed into the step, so twice this is all that ever waits.
pub const MOST_LATE: usize = 1024;

/// A control of the rack an event plays, set for that event alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lock {
    control: Control,
    position: f32,
}

impl Lock {
    /// A control at a position from 0 to 1. One outside is brought to the nearest end,
    /// and one that is not a number to 0.
    pub fn new(control: Control, position: f32) -> Self {
        Self {
            control,
            position: sanitize_unit(position),
        }
    }

    pub const fn control(&self) -> Control {
        self.control
    }

    pub const fn position(&self) -> f32 {
        self.position
    }
}

/// When an event starts: how far past the start of the step it is written on, in
/// steps.
///
/// A note is written somewhere in its step, short of the next ([`Offset`]), and a feel
/// plays every second step late by up to [`Lateness::MOST`]. So an event starts in the
/// step it is written on, or early in the one played after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start(f32);

impl Start {
    /// The latest an event starts: written at the latest place in its step, in a step
    /// played as late as a step is played.
    pub const LATEST: Self = Self(Offset::LATEST.get() + Lateness::MOST.get());

    /// Where a note written at `offset` of its step starts when the step is played on
    /// time.
    pub const fn on_time(offset: Offset) -> Self {
        Self(offset.get())
    }

    /// Where a note written at `offset` of its step starts when the step is played
    /// `late`.
    pub const fn played(offset: Offset, late: Lateness) -> Self {
        Self(offset.get() + late.get())
    }

    /// How far past the start of its step, in steps.
    pub const fn steps(self) -> f32 {
        self.0
    }
}

/// Something sounding on a rack at a step, as a score keeps it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Entry {
    rack: Slot,
    lane: Option<LaneId>,
    start: Start,
    tones: Sounded,
    /// Where its locks start among the score's, and how many they are.
    locks: (u32, u16),
}

/// Something sounding on a rack at a step, with the controls of the rack it locks.
/// A score hands its events out; none is made anywhere else.
#[derive(Clone, Copy, Debug)]
pub struct Event<'s> {
    entry: &'s Entry,
    locks: &'s [Lock],
}

impl<'s> Event<'s> {
    /// The rack that plays it, as a slot of the score's sound.
    pub const fn rack(&self) -> Slot {
        self.entry.rack
    }

    /// The lane it was written on, when it comes from one.
    pub const fn lane(&self) -> Option<LaneId> {
        self.entry.lane
    }

    /// When it starts, past the start of the step it is written on.
    pub const fn start(&self) -> Start {
        self.entry.start
    }

    /// The tones it sounds, each with the note its key gave it.
    pub const fn tones(&self) -> &'s Sounded {
        &self.entry.tones
    }

    /// What it holds its rack's controls at, for itself alone.
    pub const fn locks(&self) -> &'s [Lock] {
        self.locks
    }
}

/// What stretch of the transport a score covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    /// A whole song from its first step, and what happens at its end.
    Song { end: EndRule },
    /// A window that slides along with a live transport: the score's steps from
    /// transport step `from`, each held in the slot its transport step falls on when
    /// counted round the window. `stop_at` is the transport step playback stops at,
    /// when what is playing ends by stopping.
    Live { from: u64, stop_at: Option<u64> },
}

/// How fast a score plays: one tempo, or a tempo for each step.
#[derive(Clone, Debug, PartialEq)]
pub struct Tempo {
    base: Bpm,
    /// Empty when every step is at `base`.
    steps: Vec<Bpm>,
}

impl Tempo {
    pub const fn steady(base: Bpm) -> Self {
        Self {
            base,
            steps: Vec::new(),
        }
    }

    /// The song's own tempo with the tempo of each step. Steps that all keep the
    /// song's tempo are a steady tempo, so that a new one takes hold at once.
    pub fn stepped(base: Bpm, steps: Vec<Bpm>) -> Self {
        if steps.iter().all(|step| *step == base) {
            Self::steady(base)
        } else {
            Self { base, steps }
        }
    }

    /// The song's own tempo.
    pub const fn base(&self) -> Bpm {
        self.base
    }

    /// The tempo of a step, by its slot in the score.
    pub fn at(&self, slot: usize) -> Bpm {
        self.steps.get(slot).copied().unwrap_or(self.base)
    }

    pub fn is_steady(&self) -> bool {
        self.steps.is_empty()
    }
}

/// Why a score is not made, or not played with a new tempo and sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A score has at least one step and no more than a song may.
    Steps,
    /// The tempo is written for a different number of steps.
    Tempo,
    /// The sound is written for a different number of steps.
    Sound { score: usize, sound: usize },
    /// A rack an event plays has no instrument to play it.
    Silent(RackId),
    /// A rack's instrument does not take a lock an event has on that control.
    Lock(Undrivable),
    /// More events than a score addresses.
    TooMuch,
    /// The racks are not the ones the score was made with, in their places.
    OtherRacks,
}

/// Why a score being written does not take an event at the slot it is written at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Untaken {
    /// The score has no such slot.
    PastEnd,
    /// The sound has no such rack.
    NoRack(RackId),
    /// The rack has no instrument to play it.
    Silent(RackId),
    /// The rack's instrument does not take a lock on that control.
    Lock(Undrivable),
    /// One control is locked twice by the event.
    LockedTwice,
    /// The event has more locks than a voice holds.
    TooManyLocks,
    /// More locks than a score addresses.
    TooMuch,
    /// The slot already has [`MOST_LATE`] events that start after its step begins.
    TooManyLate,
}

fn fitted(steps: usize, tempo: &Tempo, sound: &Sound) -> Result<(), Refused> {
    if !(1..=MAX_SONG_STEPS).contains(&steps) {
        return Err(Refused::Steps);
    }
    if !tempo.is_steady() && tempo.steps.len() != steps {
        return Err(Refused::Tempo);
    }
    if sound.steps() != steps {
        return Err(Refused::Sound {
            score: steps,
            sound: sound.steps(),
        });
    }
    Ok(())
}

/// What sounds at each step, and the sound it is played with.
#[derive(Clone, Debug, PartialEq)]
pub struct Score {
    span: Span,
    tempo: Tempo,
    /// For each step, where its events start and end among `events`.
    steps: Vec<(u32, u32)>,
    /// Step by step. Within a step in the order they start, then by rack, then in the
    /// order of their lanes.
    events: Vec<Entry>,
    locks: Vec<Lock>,
    /// The racks that play at least one event, in the order of their identities.
    sounding: Vec<RackId>,
    sound: Sound,
}

impl Score {
    pub const fn span(&self) -> Span {
        self.span
    }

    pub const fn tempo(&self) -> &Tempo {
        &self.tempo
    }

    pub const fn sound(&self) -> &Sound {
        &self.sound
    }

    /// How many steps it holds.
    pub fn steps(&self) -> usize {
        self.steps.len()
    }

    /// The slot that holds a transport step, when the score covers it. A song that
    /// loops covers every step; one that ends covers none past its end.
    pub fn slot(&self, transport: u64) -> Option<usize> {
        let steps = self.steps.len() as u64;
        let covered = match self.span {
            Span::Live { from, .. } => (from..from.saturating_add(steps)).contains(&transport),
            Span::Song { end } => end == EndRule::Loop || transport < steps,
        };
        let slot = transport.checked_rem(steps).filter(|_| covered)?;
        usize::try_from(slot).ok()
    }

    /// The events of a slot, in the order they sound.
    pub fn events_in(&self, slot: usize) -> impl ExactSizeIterator<Item = Event<'_>> + Clone {
        let (start, end) = self.steps.get(slot).copied().unwrap_or((0, 0));
        let entries = self.events.get(start as usize..end as usize).unwrap_or(&[]);
        entries.iter().map(|entry| Event {
            entry,
            locks: self.locks_of(entry),
        })
    }

    /// The events of a transport step, in the order they sound.
    pub fn events_at(&self, transport: u64) -> impl ExactSizeIterator<Item = Event<'_>> + Clone {
        // No slot holds `usize::MAX`: a score has no more than a song's steps.
        self.events_in(self.slot(transport).unwrap_or(usize::MAX))
    }

    /// Where the transport comes to rest when playing reaches a step it stops at: a
    /// song that ends by stopping goes back to its start, and a live window stops
    /// where it was told to.
    pub fn stops_at(&self, transport: u64) -> Option<u64> {
        match self.span {
            Span::Live { stop_at, .. } => stop_at.filter(|&stop| transport >= stop),
            Span::Song { end } => {
                (end == EndRule::Stop && transport >= self.steps.len() as u64).then_some(0)
            }
        }
    }

    /// Where the lanes of this score's sound are read for a place on the transport,
    /// in steps, which may fall within a step. A song that ends, by stopping or by
    /// playing on past its end, holds what its last step has from that step on: only
    /// one that loops goes on towards its first step again.
    pub fn lanes_at(&self, transport: f64) -> f64 {
        match self.span {
            Span::Song {
                end: EndRule::Stop | EndRule::Continue,
            } => transport.min(self.steps.len().saturating_sub(1) as f64),
            Span::Song { end: EndRule::Loop } | Span::Live { .. } => transport,
        }
    }

    /// Where the lanes of this score's sound are read at `frac` (`0.0..=1.0`) of the way
    /// through `step`, without crossing into `step + 1` on held lanes.
    ///
    /// A song that ends, by stopping or by playing on past its end, holds what its last
    /// step has from that step on (`frac == 0.0`); only one that loops or a live window
    /// ramps through its last step towards the first again.
    pub fn lanes_within_step(&self, step: u64, frac: f32) -> (u64, f32) {
        let f = sanitize_unit(frac);
        match self.span {
            Span::Song {
                end: EndRule::Stop | EndRule::Continue,
            } => {
                let last = self.steps.len().saturating_sub(1) as u64;
                if step >= last {
                    (last, 0.0)
                } else {
                    (step, f)
                }
            }
            Span::Song { end: EndRule::Loop } | Span::Live { .. } => (step, f),
        }
    }

    /// The locks an entry of this score holds.
    fn locks_of(&self, entry: &Entry) -> &[Lock] {
        let (start, count) = entry.locks;
        let start = start as usize;
        self.locks
            .get(start..start + usize::from(count))
            .unwrap_or(&[])
    }

    /// The racks that play at least one event, in the order of their identities.
    pub fn sounding(&self) -> &[RackId] {
        &self.sounding
    }

    /// The same events played with another sound and at another tempo. The sound has
    /// the racks this score was made with, in their places, and its instruments take
    /// every lock.
    pub fn played_with(&self, tempo: Tempo, sound: Sound) -> Result<Self, Refused> {
        fitted(self.steps(), &tempo, &sound)?;
        let ids = |sound: &Sound| {
            let racks = sound.mixer().racks().iter();
            racks.map(|rack| rack.id()).collect::<Vec<_>>()
        };
        if ids(&sound) != ids(&self.sound) {
            return Err(Refused::OtherRacks);
        }
        for entry in &self.events {
            let rack = sound.rack(entry.rack).ok_or(Refused::OtherRacks)?;
            if rack.instrument().is_none() {
                return Err(Refused::Silent(rack.id()));
            }
            for lock in self.locks_of(entry) {
                rack.drivable(lock.control).map_err(Refused::Lock)?;
            }
        }
        Ok(Self {
            tempo,
            sound,
            ..self.clone()
        })
    }
}

/// The events written at a step of a score being made.
#[derive(Clone, Debug, Default)]
struct Written {
    /// Each with where its lane lies among the lanes.
    events: Vec<(usize, Entry)>,
    /// How many of them start after the step begins.
    late: usize,
}

/// Makes a score, event by event.
#[derive(Clone, Debug)]
pub struct Builder {
    span: Span,
    tempo: Tempo,
    sound: Sound,
    /// Where each lane of the song lies in its order.
    lanes: HashMap<LaneId, usize>,
    /// The events of each step, each with where its lane lies among the lanes.
    steps: Vec<Written>,
    locks: Vec<Lock>,
    sounding: BTreeSet<RackId>,
}

impl Builder {
    /// A score of so many steps with nothing sounding yet. `lanes` are the song's, in
    /// its order: events that reach one rack at the same instant sound in that order,
    /// and those of no lane after them.
    pub fn new(
        span: Span,
        steps: usize,
        tempo: Tempo,
        sound: Sound,
        lanes: impl IntoIterator<Item = LaneId>,
    ) -> Result<Self, Refused> {
        fitted(steps, &tempo, &sound)?;
        let mut order = HashMap::new();
        for (at, lane) in lanes.into_iter().enumerate() {
            order.entry(lane).or_insert(at);
        }
        Ok(Self {
            span,
            tempo,
            sound,
            lanes: order,
            steps: vec![Written::default(); steps],
            locks: Vec::new(),
            sounding: BTreeSet::new(),
        })
    }

    /// The sound the score is played with.
    pub const fn sound(&self) -> &Sound {
        &self.sound
    }

    /// How many steps the score has.
    pub fn steps(&self) -> usize {
        self.steps.len()
    }

    /// Sounds these tones on a rack at a slot of the score, starting `start` past the
    /// start of the slot's step, with these controls of the rack locked for them.
    pub fn play(
        &mut self,
        slot: usize,
        rack: RackId,
        lane: Option<LaneId>,
        start: Start,
        tones: Sounded,
        locks: &[Lock],
    ) -> Result<(), Untaken> {
        let Some(written) = self.steps.get(slot) else {
            return Err(Untaken::PastEnd);
        };
        let late = start.0 > 0.0;
        if late && written.late >= MOST_LATE {
            return Err(Untaken::TooManyLate);
        }
        let at = self.sound.slot_of(rack).ok_or(Untaken::NoRack(rack))?;
        let held = self.sound.rack(at).ok_or(Untaken::NoRack(rack))?;
        if held.instrument().is_none() {
            return Err(Untaken::Silent(rack));
        }
        if locks.len() > MAX_NOTE_CONTROLS {
            return Err(Untaken::TooManyLocks);
        }
        for (index, lock) in locks.iter().enumerate() {
            held.drivable(lock.control).map_err(Untaken::Lock)?;
            if locks
                .iter()
                .take(index)
                .any(|other| other.control == lock.control)
            {
                return Err(Untaken::LockedTwice);
            }
        }
        let first = u32::try_from(self.locks.len()).map_err(|_| Untaken::TooMuch)?;
        let order = lane.and_then(|lane| self.lanes.get(&lane).copied());
        let event = Entry {
            rack: at,
            lane,
            start,
            tones,
            // No more than `MAX_NOTE_CONTROLS`.
            locks: (first, locks.len() as u16),
        };
        let written = self.steps.get_mut(slot).ok_or(Untaken::PastEnd)?;
        self.locks.extend_from_slice(locks);
        written.events.push((order.unwrap_or(usize::MAX), event));
        written.late += usize::from(late);
        self.sounding.insert(rack);
        Ok(())
    }

    /// The score.
    pub fn finish(self) -> Result<Score, Refused> {
        let written = self.steps.iter().map(|step| step.events.len()).sum();
        let mut events = Vec::with_capacity(written);
        let mut steps = Vec::with_capacity(self.steps.len());
        for Written {
            events: mut step, ..
        } in self.steps
        {
            step.sort_by(|(lane_a, a), (lane_b, b)| {
                let starts = a.start.0.total_cmp(&b.start.0);
                starts.then(a.rack.cmp(&b.rack)).then(lane_a.cmp(lane_b))
            });
            let start = u32::try_from(events.len()).map_err(|_| Refused::TooMuch)?;
            events.extend(step.into_iter().map(|(_, event)| event));
            let end = u32::try_from(events.len()).map_err(|_| Refused::TooMuch)?;
            steps.push((start, end));
        }
        Ok(Score {
            span: self.span,
            tempo: self.tempo,
            steps,
            events,
            locks: self.locks,
            sounding: self.sounding.into_iter().collect(),
            sound: self.sound,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_id::id;
    use cadence_music::note::{NoteGate, Tone, Velocity};
    use cadence_sound::control::InstrumentParam;
    use cadence_sound::instrument::{Instrument, RackParam, ZoneParam};
    use cadence_sound::mixer::{LiveFlags, Mixer, MixerName, Rack, Strip};
    use std::sync::Arc;

    const LEAD: RackId = id!(RackId(1));
    const ROOM: RackId = id!(RackId(2));
    const BASS: RackId = id!(RackId(3));
    const NOWHERE: RackId = id!(RackId(99));
    const FIRST: LaneId = id!(LaneId(1));
    const SECOND: LaneId = id!(LaneId(2));

    /// Two synths with an empty rack between them.
    fn sound(steps: usize) -> Sound {
        let named = |text| MixerName::new(text).unwrap();
        let racks = vec![
            Rack::playing(LEAD, named("Lead"), Instrument::default()),
            Rack::empty(ROOM, named("Room")),
            Rack::playing(BASS, named("Bass"), Instrument::default()),
        ];
        let mixer = Mixer::new(Strip::master(), racks, Vec::new()).unwrap();
        Sound::new(mixer, LiveFlags::default(), Arc::from([]), steps, Err)
            .expect("nothing followed")
    }

    fn tempo() -> Tempo {
        Tempo::steady(Bpm::new(120.0).unwrap())
    }

    fn looping(steps: usize) -> Builder {
        let span = Span::Song { end: EndRule::Loop };
        Builder::new(span, steps, tempo(), sound(steps), [FIRST, SECOND]).unwrap()
    }

    fn note(number: i32) -> Sounded {
        Tones::one(Tone {
            pitch: MidiNote::nearest(number),
            velocity: Velocity::DEFAULT,
            gate: NoteGate::DEFAULT,
        })
    }

    fn gain(position: f32) -> Lock {
        let gain = InstrumentParam::Rack {
            param: RackParam::Gain,
        };
        Lock::new(gain.into(), position)
    }

    /// Where an event starts, past the start of its step: on time within it, and
    /// in a step played as late as a step is played past it.
    fn start(steps: f32) -> Start {
        match Offset::new(steps) {
            Some(offset) => Start::on_time(offset),
            None => {
                let written = Offset::new(steps - Lateness::MOST.get()).unwrap();
                Start::played(written, Lateness::MOST)
            }
        }
    }

    #[test]
    fn an_event_starts_where_it_is_written_and_later_by_as_late_as_its_step_is_played() {
        let half = Offset::new(0.5).unwrap();
        assert_eq!(Start::on_time(half).steps(), 0.5);
        assert_eq!(Start::played(half, Lateness::ON_TIME), Start::on_time(half));
        assert_eq!(Start::played(half, Lateness::clamped(0.25)).steps(), 0.75);
        assert_eq!(Start::played(half, Lateness::MOST).steps(), 0.95);
        let latest = Start::played(Offset::LATEST, Lateness::MOST);
        assert_eq!(latest, Start::LATEST);
        assert!(latest.steps() > 1.449_999 && latest.steps() < 1.45);
    }

    #[test]
    fn events_sound_in_the_order_they_start_then_by_rack_then_by_lane() {
        let mut score = looping(4);
        let mut play = |rack, lane, steps, number| {
            score
                .play(1, rack, lane, start(steps), note(number), &[])
                .unwrap();
        };
        play(BASS, Some(FIRST), 0.0, 36);
        play(LEAD, None, 0.0, 60);
        play(LEAD, Some(SECOND), 0.0, 62);
        play(LEAD, Some(FIRST), 1.25, 69);
        play(LEAD, Some(FIRST), 0.5, 67);
        play(LEAD, Some(FIRST), 0.0, 64);
        let score = score.finish().unwrap();
        let heard = |slot| {
            let events = score.events_in(slot);
            events
                .map(|event| event.tones().lead().pitch.get())
                .collect::<Vec<_>>()
        };
        assert_eq!(heard(1), [64, 62, 60, 36, 67, 69]);
        assert_eq!(heard(0), []);
        assert_eq!(heard(9), []);
        let first = score.events_in(1).next().unwrap();
        assert_eq!(
            (first.lane(), first.start()),
            (Some(FIRST), Start::on_time(Offset::START))
        );
        let last = score.events_in(1).last().unwrap();
        assert_eq!(last.start(), start(1.25));
        assert_eq!(score.sound().rack(first.rack()).map(Rack::id), Some(LEAD));
        assert_eq!(score.sounding(), [LEAD, BASS]);
        assert_eq!(score.steps(), 4);
    }

    #[test]
    fn an_event_plays_a_rack_with_an_instrument_at_a_step_of_the_score() {
        let mut score = looping(4);
        let mut play = |slot, rack| {
            score.play(
                slot,
                rack,
                None,
                Start::on_time(Offset::START),
                note(60),
                &[],
            )
        };
        assert_eq!(play(4, LEAD), Err(Untaken::PastEnd));
        assert_eq!(play(0, NOWHERE), Err(Untaken::NoRack(NOWHERE)));
        assert_eq!(play(0, ROOM), Err(Untaken::Silent(ROOM)));
        assert_eq!(play(3, LEAD), Ok(()));
    }

    #[test]
    fn a_step_holds_so_many_events_that_start_after_it_begins_and_any_on_it() {
        let mut score = looping(4);
        let mut play = |slot, steps| score.play(slot, LEAD, None, start(steps), note(60), &[]);
        for _ in 0..512 {
            assert_eq!(play(1, 0.5), Ok(()));
            assert_eq!(play(1, 1.25), Ok(()));
        }
        assert_eq!(play(1, 0.25), Err(Untaken::TooManyLate));
        assert_eq!(play(1, 1.0), Err(Untaken::TooManyLate));
        assert_eq!(play(1, 0.0), Ok(()));
        assert_eq!(play(2, 0.25), Ok(()));
        let score = score.finish().unwrap();
        assert_eq!(score.events_in(1).len(), 1025);
    }

    #[test]
    fn an_event_locks_controls_its_instrument_takes_each_once() {
        let mut score = looping(4);
        let mut play = |locks: &[Lock]| {
            score.play(
                0,
                LEAD,
                None,
                Start::on_time(Offset::START),
                note(60),
                locks,
            )
        };
        let zone = sound(4).mixer().instrument(LEAD).unwrap().zones()[0].0;
        let structural = InstrumentParam::Zone {
            zone,
            param: ZoneParam::VoiceMode,
        };
        assert_eq!(
            play(&[Lock::new(structural.into(), 0.0)]),
            Err(Untaken::Lock(Undrivable::Structural))
        );
        assert_eq!(play(&[gain(0.2), gain(0.4)]), Err(Untaken::LockedTwice));
        assert_eq!(
            play(&[gain(0.5); MAX_NOTE_CONTROLS + 1]),
            Err(Untaken::TooManyLocks)
        );
        assert_eq!(play(&[]), Ok(()));
        assert_eq!(play(&[gain(1.5)]), Ok(()));
        let score = score.finish().unwrap();
        let locks: Vec<&[Lock]> = score.events_in(0).map(|event| event.locks()).collect();
        assert_eq!(locks, [&[][..], &[gain(1.0)][..]]);
        assert_eq!(gain(f32::NAN).position(), 0.0);
    }

    #[test]
    fn a_score_covers_a_song_or_a_window_of_the_transport() {
        let over = |span| {
            let mut score = Builder::new(span, 4, tempo(), sound(4), []).unwrap();
            for slot in [0, 1] {
                let once = score.play(
                    slot,
                    LEAD,
                    None,
                    Start::on_time(Offset::START),
                    note(60),
                    &[],
                );
                once.unwrap();
            }
            score.finish().unwrap()
        };
        let looping = over(Span::Song { end: EndRule::Loop });
        assert_eq!((looping.slot(1), looping.slot(5)), (Some(1), Some(1)));
        assert_eq!(
            (looping.events_at(4).len(), looping.events_at(5).len()),
            (1, 1)
        );
        // Past the end of a song that ends, no step plays anything: not even what the
        // first step has, where it would come round.
        for end in [EndRule::Stop, EndRule::Continue] {
            let ending = over(Span::Song { end });
            assert_eq!((ending.slot(3), ending.slot(4)), (Some(3), None));
            assert_eq!(
                (ending.events_at(0).len(), ending.events_at(1).len()),
                (1, 1)
            );
            assert_eq!(
                (ending.events_at(4).len(), ending.events_at(5).len()),
                (0, 0)
            );
            assert_eq!(ending.span(), Span::Song { end });
        }
        // A live window holds each transport step in the slot it falls on counted
        // round the window, wherever the window starts.
        let live = over(Span::Live {
            from: 6,
            stop_at: None,
        });
        assert_eq!(
            (live.slot(5), live.slot(6), live.slot(9)),
            (None, Some(2), Some(1))
        );
        assert_eq!(live.slot(10), None);
        assert_eq!((live.events_at(9).len(), live.events_at(6).len()), (1, 0));
        assert_eq!((live.events_at(8).len(), live.events_at(12).len()), (1, 0));

        // Playing stops on reaching the end of a song that ends by stopping, and goes
        // back to the start; a live window stops where it is told to, and stays.
        let stopping = over(Span::Song { end: EndRule::Stop });
        assert_eq!(
            (stopping.stops_at(3), stopping.stops_at(4)),
            (None, Some(0))
        );
        assert_eq!((looping.stops_at(4), live.stops_at(99)), (None, None));
        let told = over(Span::Live {
            from: 6,
            stop_at: Some(8),
        });
        assert_eq!(
            (told.stops_at(7), told.stops_at(8), told.stops_at(9)),
            (None, Some(8), Some(8))
        );

        // Lanes are read where the transport is. A song that ends, by stopping or by
        // playing on, holds what its last step has through that step and past it.
        for end in [EndRule::Stop, EndRule::Continue] {
            let ending = over(Span::Song { end });
            assert_eq!(
                (
                    ending.lanes_at(2.5),
                    ending.lanes_at(3.5),
                    ending.lanes_at(9.0)
                ),
                (2.5, 3.0, 3.0)
            );
            assert_eq!(
                (
                    ending.lanes_within_step(2, 1.0),
                    ending.lanes_within_step(3, 0.5),
                    ending.lanes_within_step(3, 1.0),
                    ending.lanes_within_step(9, 0.75),
                ),
                ((2, 1.0), (3, 0.0), (3, 0.0), (3, 0.0))
            );
        }
        for score in [&looping, &live] {
            assert_eq!((score.lanes_at(2.5), score.lanes_at(9.25)), (2.5, 9.25));
            assert_eq!(
                (
                    score.lanes_within_step(3, 1.0),
                    score.lanes_within_step(9, 0.25),
                ),
                ((3, 1.0), (9, 0.25))
            );
        }
    }

    #[test]
    fn a_score_has_steps_a_tempo_and_a_sound_that_fit_each_other() {
        let span = Span::Song { end: EndRule::Stop };
        let make = |steps, tempo: Tempo, sound: Sound| {
            Builder::new(span, steps, tempo, sound, []).map(|_| ())
        };
        assert_eq!(make(0, tempo(), sound(0)), Err(Refused::Steps));
        let many = MAX_SONG_STEPS + 1;
        assert_eq!(make(many, tempo(), sound(many)), Err(Refused::Steps));
        let mismatch = Refused::Sound { score: 4, sound: 8 };
        assert_eq!(make(4, tempo(), sound(8)), Err(mismatch));

        let bpm = |bpm| Bpm::new(bpm).unwrap();
        let base = bpm(120.0);
        let rising = Tempo::stepped(base, vec![bpm(120.0), bpm(124.0), bpm(128.0)]);
        assert_eq!(make(4, rising.clone(), sound(4)), Err(Refused::Tempo));
        assert_eq!(make(3, rising.clone(), sound(3)), Ok(()));
        assert_eq!(
            (rising.at(0), rising.at(2), rising.at(9)),
            (base, bpm(128.0), base)
        );
        assert!(!rising.is_steady() && rising.base() == base);
        // Steps that all keep the song's tempo are one tempo, whatever their number.
        let level = Tempo::stepped(base, vec![base; 3]);
        assert!(level.is_steady());
        assert_eq!(make(4, level, sound(4)), Ok(()));
        // A step off the song's tempo by however little is a tempo of its own, in a
        // score of any number of steps.
        let nudged = bpm(120.0 + 1e-10);
        assert!(!Tempo::stepped(base, vec![base, nudged, base]).is_steady());
        let one = Tempo::stepped(base, vec![nudged]);
        assert!(!one.is_steady() && one.at(0) == nudged);
        assert!(!Tempo::stepped(base, vec![base, nudged]).is_steady());
        assert!(Tempo::stepped(base, vec![base]).is_steady());
    }

    #[test]
    fn the_same_events_are_played_with_another_sound_of_the_same_racks() {
        let mut score = looping(4);
        let locked = score.play(0, BASS, Some(FIRST), start(1.25), note(36), &[gain(0.5)]);
        locked.unwrap();
        let score = score.finish().unwrap();
        let faster = Tempo::steady(Bpm::new(140.0).unwrap());

        let again = score.played_with(faster.clone(), sound(4)).unwrap();
        assert_eq!(again.tempo(), &faster);
        let events = |score: &Score| {
            let events = score.events_in(0).map(|event| {
                let sound = score.sound().rack(event.rack()).map(Rack::id);
                (sound, event.lane(), event.start(), *event.tones())
            });
            events.collect::<Vec<_>>()
        };
        assert_eq!(events(&again), events(&score));
        let locks = again.events_in(0).map(|event| event.locks());
        assert_eq!(locks.collect::<Vec<_>>(), [[gain(0.5)]]);

        let refused = |sound| score.played_with(faster.clone(), sound).err();
        assert_eq!(
            score.played_with(score.tempo().clone(), sound(4)),
            Ok(score.clone())
        );
        let mismatch = Refused::Sound { score: 4, sound: 8 };
        assert_eq!(refused(sound(8)), Some(mismatch));
        let named = |text| MixerName::new(text).unwrap();
        let with = |racks: Vec<Rack>| {
            let mixer = Mixer::new(Strip::master(), racks, Vec::new()).unwrap();
            Sound::new(mixer, LiveFlags::default(), Arc::from([]), 4, Err)
                .expect("nothing followed")
        };
        let fewer = with(vec![Rack::playing(
            LEAD,
            named("Lead"),
            Instrument::default(),
        )]);
        assert_eq!(refused(fewer), Some(Refused::OtherRacks));
        let silenced = with(vec![
            Rack::playing(LEAD, named("Lead"), Instrument::default()),
            Rack::empty(ROOM, named("Room")),
            Rack::empty(BASS, named("Bass")),
        ]);
        assert_eq!(refused(silenced), Some(Refused::Silent(BASS)));
    }
}
