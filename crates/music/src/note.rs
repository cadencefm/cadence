//! A note as it is written: where in its step it starts, the tones it sounds, and on
//! which passes it sounds at all.

use crate::pitch::Pitch;
use cadence_dsp::finite::sanitize_clamp;
use std::fmt;
use std::ops::{Deref, DerefMut, Range};

/// How hard a tone is played, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Velocity(f32);

impl Default for Velocity {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Velocity {
    pub const MIN: Self = Self(0.0);
    pub const MAX: Self = Self(1.0);
    pub const DEFAULT: Self = Self(0.8);

    pub fn new(velocity: f32) -> Option<Self> {
        (Self::MIN.0..=Self::MAX.0)
            .contains(&velocity)
            .then_some(Self(velocity))
    }

    /// The velocity nearest a number: one out of range stops at the end it is past,
    /// and one that is no number is the default.
    pub fn clamped(velocity: f32) -> Self {
        let (low, high) = (Self::MIN.0, Self::MAX.0);
        Self(sanitize_clamp(velocity, low, high, Self::DEFAULT.0))
    }

    /// From the seven bits a MIDI message carries.
    pub fn from_midi(velocity: u8) -> Self {
        Self(f32::from(velocity.min(127)) / 127.0)
    }

    /// As the seven bits a MIDI message carries.
    pub fn to_midi(self) -> u8 {
        (self.0 * 127.0).round() as u8
    }

    pub const fn as_f32(self) -> f32 {
        self.0
    }

    /// This velocity so many times over, stopping at either end, however far past
    /// it the factor would take it. A factor that is no number changes nothing.
    pub fn scaled(self, factor: f32) -> Self {
        Self(scaled(self.0, factor, Self::MIN.0, Self::MAX.0))
    }
}

/// How long a tone is held, in steps.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct NoteGate(f32);

impl Default for NoteGate {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl NoteGate {
    pub const MIN: Self = Self(0.05);
    pub const MAX: Self = Self(64.0);
    pub const DEFAULT: Self = Self(0.75);

    pub fn new(steps: f32) -> Option<Self> {
        (Self::MIN.0..=Self::MAX.0)
            .contains(&steps)
            .then_some(Self(steps))
    }

    /// The gate nearest a length: one out of range stops at the end it is past, and
    /// one that is no number is the default.
    pub fn clamped(steps: f32) -> Self {
        let (low, high) = (Self::MIN.0, Self::MAX.0);
        Self(sanitize_clamp(steps, low, high, Self::DEFAULT.0))
    }

    pub const fn as_f32(self) -> f32 {
        self.0
    }

    /// This gate so many times over, stopping at either end, however far past it the
    /// factor would take it. A factor that is no number changes nothing.
    pub fn scaled(self, factor: f32) -> Self {
        Self(scaled(self.0, factor, Self::MIN.0, Self::MAX.0))
    }
}

/// `value` so many times over, held between `low` and `high`. A product too large
/// for a number stops at the end it passes; one that is no number, from a factor
/// that is none or from no value made infinitely many, leaves `value` as it is.
fn scaled(value: f32, factor: f32, low: f32, high: f32) -> f32 {
    let product = value * factor;
    if product.is_nan() {
        value
    } else {
        product.clamp(low, high)
    }
}

/// On which passes of its node a note sounds: on one `turn` of every `every`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepCondition {
    turn: u8,
    every: u8,
}

impl Default for StepCondition {
    fn default() -> Self {
        Self::ALWAYS
    }
}

impl StepCondition {
    pub const MAX_EVERY: u8 = 16;
    pub const ALWAYS: Self = Self { turn: 1, every: 1 };

    /// The turns it steps through under a hand, in order.
    const STEPPED: [Self; 12] = {
        const fn on(turn: u8, every: u8) -> StepCondition {
            StepCondition { turn, every }
        }
        [
            on(1, 1),
            on(1, 2),
            on(2, 2),
            on(1, 3),
            on(2, 3),
            on(3, 3),
            on(1, 4),
            on(2, 4),
            on(3, 4),
            on(4, 4),
            on(4, 8),
            on(8, 8),
        ]
    };

    /// On the `turn`th pass of every `every`, counting turns from 1.
    pub const fn new(turn: u8, every: u8) -> Option<Self> {
        if 1 <= turn && turn <= every && every <= Self::MAX_EVERY {
            Some(Self { turn, every })
        } else {
            None
        }
    }

    pub const fn turn(self) -> u8 {
        self.turn
    }

    pub const fn every(self) -> u8 {
        self.every
    }

    pub const fn is_always(self) -> bool {
        self.every == 1
    }

    /// Whether the note sounds on a pass of its node, counting passes from 0 at the
    /// node's start and below it before then.
    pub const fn sounds_on(self, pass: i64) -> bool {
        pass.rem_euclid(self.every as i64) == self.turn as i64 - 1
    }

    /// The next of the turns a hand steps through, or the one before when `delta` is
    /// below zero. A condition that is none of them steps from the first.
    pub fn cycle(self, delta: i8) -> Self {
        let count = Self::STEPPED.len() as isize;
        let from = Self::STEPPED.iter().position(|&stepped| stepped == self);
        let next = from.unwrap_or(0) as isize + isize::from(delta);
        Self::STEPPED[next.rem_euclid(count) as usize]
    }
}

impl fmt::Display for StepCondition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.turn, self.every)
    }
}

/// Where in its step a note starts: from 0 at the step's start to [`Offset::LATEST`],
/// just short of the next step. Offsets are ordered as the numbers they are, and zero
/// has no sign.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Offset(f32);

impl Offset {
    pub const START: Self = Self(0.0);
    /// The latest a note starts in its step: the last number short of the next step.
    pub const LATEST: Self = Self(1.0 - f32::EPSILON / 2.0);

    pub fn new(offset: f32) -> Option<Self> {
        (Self::START.0..=Self::LATEST.0)
            .contains(&offset)
            .then(|| Self::of(offset))
    }

    /// The place in the step nearest a number: one before the step is its start, one
    /// at the next step or past it is the latest, and one that is no number is the
    /// start.
    pub fn clamped(offset: f32) -> Self {
        Self::of(sanitize_clamp(offset, Self::START.0, Self::LATEST.0, 0.0))
    }

    /// An offset in range, with zero unsigned.
    fn of(offset: f32) -> Self {
        Self(offset + 0.0)
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

impl Eq for Offset {}

impl PartialOrd for Offset {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Offset {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// How late a step is played, as a share of a step: from on time to
/// [`Lateness::MOST`]. A note written in a late step keeps its [`Offset`] in it, so
/// it starts that much later.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lateness(f32);

impl Lateness {
    pub const ON_TIME: Self = Self(0.0);
    /// The latest a step is played: short of half a step, so that a note written
    /// anywhere in a late step starts before the half of the step after it.
    pub const MOST: Self = Self(0.45);

    /// The lateness nearest a share of a step: one before on time is on time, one
    /// past the most is the most, and one that is no number is on time.
    pub fn clamped(share: f32) -> Self {
        let (on_time, most) = (Self::ON_TIME.0, Self::MOST.0);
        Self(sanitize_clamp(share, on_time, most, on_time) + 0.0)
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

/// How likely a note is to sound each time its turn comes, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Probability(f32);

impl Default for Probability {
    fn default() -> Self {
        Self::CERTAIN
    }
}

impl Probability {
    pub const CERTAIN: Self = Self(1.0);

    pub fn new(probability: f32) -> Option<Self> {
        (0.0..=1.0)
            .contains(&probability)
            .then_some(Self(probability))
    }

    pub const fn get(self) -> f32 {
        self.0
    }

    pub fn is_certain(self) -> bool {
        self == Self::CERTAIN
    }
}

/// How many times a note is struck, evenly across its gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Retrigger(u8);

impl Default for Retrigger {
    fn default() -> Self {
        Self::ONCE
    }
}

impl Retrigger {
    pub const ONCE: Self = Self(1);
    pub const MOST: Self = Self(8);

    pub const fn new(count: u8) -> Option<Self> {
        if 1 <= count && count <= Self::MOST.0 {
            Some(Self(count))
        } else {
            None
        }
    }

    pub const fn count(self) -> u8 {
        self.0
    }
}

/// One tone: its pitch, how hard it is played and how long it is held. As written its
/// pitch is a [`Pitch`]; as it sounds, the note a key gives that pitch.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tone<P = Pitch> {
    pub pitch: P,
    pub velocity: Velocity,
    pub gate: NoteGate,
}

impl<P> Tone<P> {
    /// The same tone at another pitch.
    pub fn pitched<Q>(self, pitch: Q) -> Tone<Q> {
        Tone {
            pitch,
            velocity: self.velocity,
            gate: self.gate,
        }
    }
}

impl From<Pitch> for Tone {
    fn from(pitch: Pitch) -> Self {
        Self {
            pitch,
            ..Self::default()
        }
    }
}

/// The tones a note sounds together: one, or a chord of up to [`MOST_TONES`]. The first
/// is the one the note is known by.
#[derive(Clone, Copy)]
pub struct Tones<P = Pitch> {
    tones: [Tone<P>; MOST_TONES],
    len: u8,
}

/// The most tones a note sounds together.
pub const MOST_TONES: usize = 6;

impl<P: Copy> Tones<P> {
    pub fn one(tone: Tone<P>) -> Self {
        Self {
            tones: [tone; MOST_TONES],
            len: 1,
        }
    }

    /// These tones, when there is at least one and no more than a note sounds.
    pub fn new(tones: &[Tone<P>]) -> Option<Self> {
        let (&lead, others) = tones.split_first()?;
        let mut together = Self::one(lead);
        others
            .iter()
            .try_for_each(|&tone| together.push(tone).then_some(()))?;
        Some(together)
    }

    /// The tone the note is known by.
    pub fn lead(&self) -> Tone<P> {
        self.tones[0]
    }

    /// Adds a tone, unless the note already sounds as many as it may.
    pub fn push(&mut self, tone: Tone<P>) -> bool {
        let Some(free) = self.tones.get_mut(usize::from(self.len)) else {
            return false;
        };
        *free = tone;
        self.len += 1;
        true
    }

    /// Takes a tone away and gives it, unless it is the only one or there is none
    /// there.
    pub fn remove(&mut self, index: usize) -> Option<Tone<P>> {
        let len = usize::from(self.len);
        if len == 1 || index >= len {
            return None;
        }
        let removed = self.tones[index];
        self.tones.copy_within(index + 1..len, index);
        self.len -= 1;
        Some(removed)
    }

    /// Each tone changed, in the same order.
    pub fn map<Q: Copy>(&self, mut change: impl FnMut(Tone<P>) -> Tone<Q>) -> Tones<Q> {
        let mut changed = Tones::one(change(self.lead()));
        for &tone in &self[1..] {
            changed.tones[usize::from(changed.len)] = change(tone);
            changed.len += 1;
        }
        changed
    }
}

impl<P> Deref for Tones<P> {
    type Target = [Tone<P>];

    fn deref(&self) -> &[Tone<P>] {
        &self.tones[..usize::from(self.len)]
    }
}

impl<P> DerefMut for Tones<P> {
    fn deref_mut(&mut self) -> &mut [Tone<P>] {
        &mut self.tones[..usize::from(self.len)]
    }
}

impl<P: PartialEq> PartialEq for Tones<P> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<P: fmt::Debug> fmt::Debug for Tones<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl From<Tone> for Tones {
    fn from(tone: Tone) -> Self {
        Self::one(tone)
    }
}

/// A note as it is written at a step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    /// Where in the step it starts.
    pub offset: Offset,
    pub tones: Tones,
    /// On which passes of its node it sounds.
    pub condition: StepCondition,
    /// How likely it is to sound when its turn comes.
    pub probability: Probability,
    pub retrigger: Retrigger,
}

impl Note {
    /// One tone at the start of the step, struck once every time the step comes.
    pub fn new(tone: Tone) -> Self {
        Self {
            offset: Offset::START,
            tones: Tones::one(tone),
            condition: StepCondition::ALWAYS,
            probability: Probability::CERTAIN,
            retrigger: Retrigger::ONCE,
        }
    }

    /// One tone of a pitch, as hard and as long as a note is by default.
    pub fn of(pitch: Pitch) -> Self {
        Self::new(pitch.into())
    }

    /// A degree of the scale, neither raised nor lowered.
    pub fn degree(number: i16) -> Self {
        Self::of(Pitch::degree(number))
    }

    /// Whether it sounds every time its step comes.
    pub fn is_unconditional(&self) -> bool {
        self.condition.is_always() && self.probability.is_certain()
    }
}

impl From<Tone> for Note {
    fn from(tone: Tone) -> Self {
        Self::new(tone)
    }
}

/// Notes written at steps. The notes of a step are kept in the order they start.
///
/// A step may be written with no notes: a rest. Where what is written is laid over
/// other notes, as a variation's changes and a play's exceptions are, a rest silences
/// the step. In a node of written notes it is the same as nothing written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Written {
    /// The step of each note, rising. Beside `notes`, one for one.
    steps: Vec<u32>,
    notes: Vec<Note>,
    /// The steps written with no notes, rising.
    rests: Vec<u32>,
}

impl Written {
    pub const fn new() -> Self {
        Self {
            steps: Vec::new(),
            notes: Vec::new(),
            rests: Vec::new(),
        }
    }

    /// Whether nothing is written at any step.
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty() && self.rests.is_empty()
    }

    fn run(&self, step: u32) -> Range<usize> {
        let from = self.steps.partition_point(|&at| at < step);
        from..from + self.steps[from..].partition_point(|&at| at == step)
    }

    /// What is written at a step: nothing, or its notes, which are none for a rest.
    pub fn at(&self, step: u32) -> Option<&[Note]> {
        let run = self.run(step);
        if run.is_empty() {
            let rest = self.rests.binary_search(&step).is_ok();
            return rest.then_some(&[]);
        }
        Some(&self.notes[run])
    }

    /// Every step that is written and its notes, in step order.
    pub fn steps(&self) -> impl Iterator<Item = (u32, &[Note])> + '_ {
        let (mut note, mut rest) = (0, 0);
        std::iter::from_fn(move || {
            let rested = self.rests.get(rest).copied();
            match self.steps.get(note).copied() {
                Some(step) if rested.is_none_or(|rested| step < rested) => {
                    let run = self.run(step);
                    note = run.end;
                    Some((step, &self.notes[run]))
                }
                _ => {
                    rest += 1;
                    Some((rested?, &[][..]))
                }
            }
        })
    }

    /// Every note and the step it is at, in order.
    pub fn notes(&self) -> impl Iterator<Item = (u32, &Note)> + '_ {
        self.steps.iter().copied().zip(&self.notes)
    }

    /// The last step anything is written at.
    pub fn last_step(&self) -> Option<u32> {
        self.steps.last().max(self.rests.last()).copied()
    }

    /// The steps written with no notes.
    pub fn rests(&self) -> impl Iterator<Item = u32> + '_ {
        self.rests.iter().copied()
    }

    /// Writes a step, in place of what was written there: these notes, a rest when
    /// there are none of them, or with `None` nothing at all.
    pub fn write(&mut self, step: u32, notes: Option<&[Note]>) {
        let run = self.run(step);
        self.steps.drain(run.clone());
        self.notes.drain(run.clone());
        let rests = notes.is_some_and(<[Note]>::is_empty);
        match self.rests.binary_search(&step) {
            Err(at) if rests => self.rests.insert(at, step),
            Ok(at) if !rests => drop(self.rests.remove(at)),
            _ => {}
        }
        let notes = notes.unwrap_or_default();
        let at = run.start;
        self.steps
            .splice(at..at, std::iter::repeat_n(step, notes.len()));
        self.notes.splice(at..at, notes.iter().copied());
        self.notes[at..at + notes.len()].sort_by_key(|note| note.offset);
    }

    /// What is written over some steps alone, counted from the first of them.
    pub fn window(&self, steps: Range<u32>) -> Self {
        let within = |written: &[u32]| {
            let from = written.partition_point(|&at| at < steps.start);
            from..from + written[from..].partition_point(|&at| at < steps.end)
        };
        let recount = |written: &[u32]| written.iter().map(|at| at - steps.start).collect();
        let (notes, rests) = (within(&self.steps), within(&self.rests));
        Self {
            steps: recount(&self.steps[notes.clone()]),
            notes: self.notes[notes].to_vec(),
            rests: recount(&self.rests[rests]),
        }
    }
}

impl Extend<(u32, Note)> for Written {
    /// Adds each note to the others written at its step, after those that start no
    /// later. The notes added are sorted once and merged with those written.
    fn extend<I: IntoIterator<Item = (u32, Note)>>(&mut self, notes: I) {
        let mut added: Vec<(u32, Note)> = notes.into_iter().collect();
        if added.is_empty() {
            return;
        }
        added.sort_by_key(|&(step, note)| (step, note.offset));
        let steps = std::mem::take(&mut self.steps);
        let notes = std::mem::take(&mut self.notes);
        let mut held = steps.into_iter().zip(notes).peekable();
        let mut added = added.into_iter().peekable();
        let place = |(step, note): &(u32, Note)| (*step, note.offset);
        (self.steps, self.notes) = std::iter::from_fn(|| match (held.peek(), added.peek()) {
            (Some(written), Some(new)) if place(new) < place(written) => added.next(),
            (Some(_), _) => held.next(),
            (None, _) => added.next(),
        })
        .unzip();
        let steps = &self.steps;
        self.rests.retain(|rest| steps.binary_search(rest).is_err());
    }
}

impl FromIterator<(u32, Note)> for Written {
    fn from_iter<I: IntoIterator<Item = (u32, Note)>>(notes: I) -> Self {
        let mut written = Self::new();
        written.extend(notes);
        written
    }
}

impl<'a> FromIterator<(u32, &'a [Note])> for Written {
    /// What [`Written::steps`] lists, written again: each step with its notes, or with
    /// none of them a rest. Of a step given twice the later holds.
    fn from_iter<I: IntoIterator<Item = (u32, &'a [Note])>>(steps: I) -> Self {
        let mut written = Self::new();
        for (step, notes) in steps {
            written.write(step, Some(notes));
        }
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::Degree;
    use cadence_notation::note::MidiNote;

    #[test]
    fn velocity_and_gate_hold_only_what_is_in_range() {
        assert_eq!(Velocity::new(0.0), Some(Velocity::MIN));
        assert_eq!(Velocity::new(1.0), Some(Velocity::MAX));
        for not_one in [-0.01, 1.01, f32::NAN, f32::INFINITY] {
            assert_eq!(Velocity::new(not_one), None);
        }
        assert_eq!(Velocity::clamped(3.0), Velocity::MAX);
        assert_eq!(Velocity::clamped(-3.0), Velocity::MIN);
        assert_eq!(Velocity::clamped(f32::NAN), Velocity::DEFAULT);
        assert_eq!(Velocity::DEFAULT.scaled(2.0), Velocity::MAX);
        assert_eq!(Velocity::MAX.scaled(0.5).as_f32(), 0.5);
        assert_eq!(Velocity::from_midi(127), Velocity::MAX);
        assert_eq!(Velocity::from_midi(255), Velocity::MAX);
        assert_eq!(
            (0..=127)
                .map(Velocity::from_midi)
                .map(Velocity::to_midi)
                .collect::<Vec<_>>(),
            (0..=127).collect::<Vec<_>>()
        );

        assert_eq!(NoteGate::new(0.05), Some(NoteGate::MIN));
        assert_eq!(NoteGate::new(64.0), Some(NoteGate::MAX));
        for not_one in [0.049, 64.01, f32::NAN] {
            assert_eq!(NoteGate::new(not_one), None);
        }
        assert_eq!(NoteGate::clamped(0.0), NoteGate::MIN);
        assert_eq!(NoteGate::clamped(f32::INFINITY), NoteGate::MAX);
        assert_eq!(NoteGate::clamped(f32::NAN), NoteGate::DEFAULT);
        assert_eq!(NoteGate::DEFAULT.scaled(1000.0), NoteGate::MAX);
    }

    #[test]
    fn a_factor_past_what_a_number_holds_stops_at_the_end_it_passes() {
        assert_eq!(Velocity::DEFAULT.scaled(f32::MAX), Velocity::MAX);
        assert_eq!(Velocity::DEFAULT.scaled(f32::INFINITY), Velocity::MAX);
        assert_eq!(Velocity::DEFAULT.scaled(-f32::MAX), Velocity::MIN);
        assert_eq!(Velocity::MIN.scaled(f32::INFINITY), Velocity::MIN);
        assert_eq!(NoteGate::MAX.scaled(f32::MAX), NoteGate::MAX);
        assert_eq!(NoteGate::DEFAULT.scaled(f32::INFINITY), NoteGate::MAX);
        assert_eq!(NoteGate::DEFAULT.scaled(f32::NEG_INFINITY), NoteGate::MIN);
        assert_eq!(Velocity::MAX.scaled(f32::NAN), Velocity::MAX);
        assert_eq!(NoteGate::MIN.scaled(f32::NAN), NoteGate::MIN);
    }

    #[test]
    fn a_condition_is_one_turn_of_so_many_passes() {
        assert_eq!(StepCondition::new(1, 1), Some(StepCondition::ALWAYS));
        for (turn, every) in [(0, 1), (2, 1), (1, 0), (1, 17), (17, 17)] {
            assert_eq!(StepCondition::new(turn, every), None);
        }
        let third = StepCondition::new(3, 4).unwrap();
        assert_eq!((third.turn(), third.every()), (3, 4));
        assert!(!third.is_always() && StepCondition::ALWAYS.is_always());
        assert_eq!(third.to_string(), "3:4");
        let sounds = |pass| third.sounds_on(pass);
        assert_eq!(
            [0, 1, 2, 3, 6, -2, -1].map(sounds),
            [false, false, true, false, true, true, false]
        );
        assert!((-5..5).all(|pass| StepCondition::ALWAYS.sounds_on(pass)));

        let second_of_two = StepCondition::new(2, 2).unwrap();
        assert_eq!(StepCondition::ALWAYS.cycle(2), second_of_two);
        assert_eq!(
            StepCondition::ALWAYS.cycle(-1),
            StepCondition::new(8, 8).unwrap()
        );
        assert_eq!(
            StepCondition::new(8, 8).unwrap().cycle(1),
            StepCondition::ALWAYS
        );
        let unlisted = StepCondition::new(5, 7).unwrap();
        assert_eq!(unlisted.cycle(1), StepCondition::new(1, 2).unwrap());
    }

    #[test]
    fn where_a_note_starts_how_likely_it_is_and_how_often_it_is_struck_are_in_range() {
        assert_eq!(Offset::new(0.0), Some(Offset::START));
        assert_eq!(Offset::new(0.99995).map(Offset::get), Some(0.99995));
        for not_one in [-0.01, 1.0, f32::NAN] {
            assert_eq!(Offset::new(not_one), None);
        }
        assert_eq!(Offset::clamped(1.5), Offset::LATEST);
        assert_eq!(Offset::clamped(-0.5), Offset::START);
        assert_eq!(Offset::clamped(f32::NAN), Offset::START);
        assert_eq!(Offset::clamped(0.25).get(), 0.25);

        // The latest a note starts is the last number before the next step, which is
        // both the largest offset made and the one a late place stops at.
        let latest = Offset::LATEST.get();
        assert!(latest < 1.0 && latest.next_up() == 1.0);
        assert_eq!(Offset::new(latest), Some(Offset::LATEST));
        assert_eq!(Offset::clamped(1.0), Offset::LATEST);
        assert_eq!(Offset::clamped(latest.next_up()), Offset::LATEST);

        // Zero has no sign, so offsets that are equal are ordered as equal.
        for zero in [Offset::new(-0.0), Some(Offset::clamped(-0.0))] {
            let zero = zero.unwrap();
            assert!(zero.get().is_sign_positive());
            assert_eq!(zero.cmp(&Offset::START), std::cmp::Ordering::Equal);
        }
        let mut offsets = [0.5, 0.0, latest, 0.25].map(Offset::clamped);
        offsets.sort();
        assert_eq!(offsets.map(Offset::get), [0.0, 0.25, 0.5, latest]);
        assert!(Offset::START < Offset::LATEST);

        assert_eq!(Lateness::clamped(0.2).get(), 0.2);
        assert_eq!(Lateness::clamped(0.45), Lateness::MOST);
        assert_eq!(Lateness::clamped(0.9), Lateness::MOST);
        assert_eq!(Lateness::clamped(-0.2), Lateness::ON_TIME);
        assert_eq!(Lateness::clamped(f32::NAN), Lateness::ON_TIME);
        assert!(Lateness::clamped(-0.0).get().is_sign_positive());
        // A note at the latest place in the latest step starts before half the step
        // after it.
        assert!(Offset::LATEST.get() + Lateness::MOST.get() < 1.5);

        assert_eq!(Probability::new(1.0), Some(Probability::CERTAIN));
        assert_eq!(
            Probability::new(0.0).map(Probability::is_certain),
            Some(false)
        );
        for not_one in [-0.01, 1.2, f32::NAN] {
            assert_eq!(Probability::new(not_one), None);
        }

        assert_eq!(Retrigger::new(1), Some(Retrigger::ONCE));
        assert_eq!(Retrigger::new(8).map(Retrigger::count), Some(8));
        assert_eq!((Retrigger::new(0), Retrigger::new(9)), (None, None));
    }

    fn tone(degree: i16) -> Tone {
        Pitch::degree(degree).into()
    }

    #[test]
    fn a_note_sounds_from_one_tone_to_six() {
        assert_eq!(Tones::<Pitch>::new(&[]), None);
        assert_eq!(Tones::new(&[tone(1); 7]), None);
        let mut chord = Tones::new(&[tone(1), tone(3), tone(5)]).unwrap();
        assert_eq!((chord.len(), chord.lead()), (3, tone(1)));
        assert_eq!(*chord, [tone(1), tone(3), tone(5)]);
        assert!(chord.push(tone(7)) && chord.push(tone(9)) && chord.push(tone(11)));
        assert!(!chord.push(tone(13)));
        let sounded = chord.map(|tone| tone.pitched(MidiNote::MIDDLE_C));
        assert_eq!(sounded.len(), MOST_TONES);
        assert!(sounded.iter().zip(chord.iter()).all(|(sounded, written)| {
            sounded.pitch == MidiNote::MIDDLE_C && sounded.velocity == written.velocity
        }));
        assert_eq!(chord.len(), MOST_TONES);

        assert_eq!(chord.remove(0), Some(tone(1)));
        assert_eq!(chord.lead(), tone(3));
        assert_eq!(chord.remove(5), None);
        assert_eq!(chord.remove(4), Some(tone(11)));
        assert_eq!(*chord, [tone(3), tone(5), tone(7), tone(9)]);

        // Tones that were taken away are not part of what is compared.
        let mut alone = Tones::new(&[tone(2), tone(4)]).unwrap();
        assert_eq!(alone.remove(1), Some(tone(4)));
        assert_eq!(alone, Tones::one(tone(2)));
        assert_eq!(alone.remove(0), None);

        chord
            .iter_mut()
            .for_each(|tone| tone.velocity = Velocity::MAX);
        assert!(chord.iter().all(|tone| tone.velocity == Velocity::MAX));
    }

    #[test]
    fn a_note_is_one_default_tone_at_the_start_of_its_step_unless_said_otherwise() {
        let note = Note::degree(3);
        assert_eq!(note.offset, Offset::START);
        assert_eq!(*note.tones, [tone(3)]);
        assert_eq!(note.tones.lead().velocity, Velocity::DEFAULT);
        assert_eq!(note.tones.lead().gate, NoteGate::DEFAULT);
        assert!(note.is_unconditional() && note.retrigger == Retrigger::ONCE);

        let kick = Pitch::Midi(MidiNote::nearest(36));
        assert_eq!(Note::of(kick).tones.lead().pitch, kick);
        let raised = Pitch::Degree(Degree::new(7, 1).unwrap());
        let accent = Tone {
            pitch: raised,
            velocity: Velocity::MAX,
            gate: NoteGate::MIN,
        };
        assert_eq!(Note::from(accent).tones.lead(), accent);

        let sometimes = Note {
            probability: Probability::new(0.5).unwrap(),
            ..note
        };
        let on_a_turn = Note {
            condition: StepCondition::new(1, 2).unwrap(),
            ..note
        };
        let twice = Note {
            retrigger: Retrigger::new(2).unwrap(),
            ..note
        };
        assert!(!sometimes.is_unconditional() && !on_a_turn.is_unconditional());
        assert!(twice.is_unconditional());
    }

    fn late(degree: i16, offset: f32) -> Note {
        Note {
            offset: Offset::new(offset).unwrap(),
            ..Note::degree(degree)
        }
    }

    #[test]
    fn notes_are_written_a_step_at_a_time_in_the_order_they_start() {
        let mut written = Written::new();
        assert!(written.is_empty());
        assert_eq!((written.at(0), written.last_step()), (None, None));

        written.write(4, Some(&[late(5, 0.5), Note::degree(1), late(3, 0.5)]));
        written.write(1, Some(&[Note::degree(2)]));
        written.write(9, Some(&[]));
        assert_eq!(
            written.at(4),
            Some(&[Note::degree(1), late(5, 0.5), late(3, 0.5)][..])
        );
        assert_eq!(written.at(1), Some(&[Note::degree(2)][..]));
        assert_eq!(written.at(9), Some(&[][..]));
        assert_eq!(written.at(5), None);
        assert_eq!(written.last_step(), Some(9));
        let steps: Vec<_> = written
            .steps()
            .map(|(step, notes)| (step, notes.len()))
            .collect();
        assert_eq!(steps, [(1, 1), (4, 3), (9, 0)]);
        let notes: Vec<_> = written.notes().map(|(step, _)| step).collect();
        assert_eq!(notes, [1, 4, 4, 4]);

        // A step is written in place of what was there.
        written.write(4, Some(&[Note::degree(7)]));
        written.write(9, Some(&[Note::degree(8)]));
        written.write(1, Some(&[]));
        assert_eq!(written.at(4), Some(&[Note::degree(7)][..]));
        assert_eq!(written.at(9), Some(&[Note::degree(8)][..]));
        assert_eq!(written.at(1), Some(&[][..]));
        written.write(1, None);
        written.write(4, None);
        written.write(6, None);
        let steps: Vec<_> = written.steps().map(|(step, _)| step).collect();
        assert_eq!(steps, [9]);
        written.write(9, None);
        assert!(written.is_empty());
        assert_eq!(written, Written::new());
    }

    #[test]
    fn notes_gathered_from_a_list_join_the_others_at_their_step() {
        let listed = [
            (8, Note::degree(1)),
            (0, late(2, 0.25)),
            (8, late(3, 0.5)),
            (0, Note::degree(4)),
            (8, Note::degree(5)),
        ];
        let mut written: Written = listed.into_iter().collect();
        assert_eq!(written.at(0), Some(&[Note::degree(4), late(2, 0.25)][..]));
        assert_eq!(
            written.at(8),
            Some(&[Note::degree(1), Note::degree(5), late(3, 0.5)][..])
        );
        let mut by_hand = Written::new();
        by_hand.write(0, Some(&[late(2, 0.25), Note::degree(4)]));
        by_hand.write(8, Some(&[Note::degree(1), late(3, 0.5), Note::degree(5)]));
        assert_eq!(written, by_hand);

        // A note added to a rest is no longer one.
        written.write(3, Some(&[]));
        written.extend([(3, Note::degree(6))]);
        assert_eq!(written.at(3), Some(&[Note::degree(6)][..]));
        let steps: Vec<_> = written.steps().map(|(step, _)| step).collect();
        assert_eq!(steps, [0, 3, 8]);

        // Notes added to those written start after any that start no later.
        written.extend([
            (8, late(9, 0.5)),
            (8, Note::degree(10)),
            (2, late(11, 0.25)),
        ]);
        assert_eq!(
            written.at(8),
            Some(
                &[
                    Note::degree(1),
                    Note::degree(5),
                    Note::degree(10),
                    late(3, 0.5),
                    late(9, 0.5),
                ][..]
            )
        );
        assert_eq!(written.at(2), Some(&[late(11, 0.25)][..]));
    }

    #[test]
    fn notes_gathered_in_any_order_are_kept_in_the_order_they_start() {
        // At each step two notes start at its start and two half way into it, each note
        // its own degree. The step's notes are listed half way, start, half way, start.
        const STEPS: u32 = 32;
        let listed = |step: u32| {
            let degree = step as i16;
            [
                late(degree + 1, 0.5),
                Note::degree(degree + 41),
                late(degree + 81, 0.5),
                Note::degree(-degree - 1),
            ]
        };
        // The same one of the four notes from every step, the steps taken in an order of
        // its own: an odd stride round the steps meets each of them once.
        let each = |which: usize, stride: u32| {
            (0..STEPS).map(move |at| {
                let step = at * stride % STEPS;
                (step, listed(step)[which])
            })
        };

        // A step's notes are in the order they start, and those that start together in
        // the order they were gathered.
        let at_once: Written = each(0, 7)
            .chain(each(1, 13))
            .chain(each(2, 23))
            .chain(each(3, 5))
            .collect();
        assert!(at_once.steps().map(|(step, _)| step).eq(0..STEPS));
        for step in 0..STEPS {
            let [first, start, last, second_start] = listed(step);
            let in_order = [start, second_start, first, last];
            assert_eq!(at_once.at(step), Some(&in_order[..]), "{step}");
        }

        // Gathered in parts onto what is written, the notes added start after those
        // written that start no later and before those written that start later, and a
        // rest where none is added stays a rest. Each part has notes at a step's start
        // and half way into it.
        let mut in_parts: Written = each(0, 7).chain(each(1, 13)).collect();
        in_parts.write(STEPS, Some(&[]));
        in_parts.extend(each(2, 23).chain(each(3, 5)));
        assert_eq!(in_parts.at(STEPS), Some(&[][..]));
        assert_eq!(in_parts.window(0..STEPS), at_once);
    }

    #[test]
    fn a_window_keeps_some_steps_and_counts_from_its_first() {
        let notes = [0, 3, 4, 7].map(|step| (step, Note::degree(step as i16)));
        let mut written: Written = notes.into_iter().collect();
        written.write(5, Some(&[]));
        written.write(2, Some(&[]));
        let listed = |written: &Written| {
            let steps = written.steps().map(|(step, notes)| (step, notes.len()));
            steps.collect::<Vec<_>>()
        };
        assert_eq!(listed(&written.window(0..4)), [(0, 1), (2, 0), (3, 1)]);
        assert_eq!(written.window(0..4).last_step(), Some(3));
        let later = written.window(3..6);
        assert_eq!(listed(&later), [(0, 1), (1, 1), (2, 0)]);
        assert_eq!(later.at(1), Some(&[Note::degree(4)][..]));
        assert_eq!(written.window(0..8), written);
        assert_eq!(written.steps().collect::<Written>(), written);
        assert_eq!(written.rests().collect::<Vec<_>>(), [2, 5]);
        assert!(written.window(8..20).is_empty() && written.window(4..4).is_empty());
    }
}
