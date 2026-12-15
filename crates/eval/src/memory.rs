//! What the walk remembers of what it has read, so as not to read it again.
//!
//! Nothing read depends on what is remembered. A reading recalled is what reading it
//! again would give; it costs what reading it again would cost, and it is not recalled
//! where reading it again would reach too deep or cost too much (`Walk::read`). So the
//! memory only saves work, and it holds no more than a stated amount: past that it
//! forgets the song steps it began to remember first.
//!
//! The walks of a window's passages share one memory, lent to whichever reads, and
//! what each keeps is kept apart from what the others do.

use crate::notes::Sounding;
use crate::stream::Hit;
use crate::walk::Remembered;
use cadence_id::NodeId;
use cadence_model::material::transform::NodeParam;
use std::collections::{BTreeMap, HashMap};

/// The most the walk remembers at once, counted as one for each song step it remembers
/// something at, each reading and each setting it keeps, and each note, lock and hit a
/// reading holds. None of those takes more than a KiB with its share of the tables
/// that find it, so what is remembered never comes to more than 64 MiB.
pub(crate) const MOST_HELD: usize = 1 << 16;

/// Something read, with what reading it cost and how many readings deep under it the
/// reading went.
#[derive(Clone, Debug)]
pub(crate) struct Kept<T> {
    pub(crate) read: T,
    pub(crate) cost: u64,
    pub(crate) reach: usize,
}

/// Which of the walks that share a memory something was kept by, and its song step:
/// none for what is read apart from the song.
type Whose = (usize, Option<u64>);

/// What is remembered of one song step, or of no step for what is read apart from the
/// song.
#[derive(Default)]
struct Step<'a> {
    notes: HashMap<Remembered, Kept<Box<[Sounding<'a>]>>>,
    hits: HashMap<Remembered, Kept<Box<[Hit]>>>,
    settings: HashMap<(NodeId, NodeParam), Kept<f32>>,
    /// How much it holds, counted as [`MOST_HELD`] counts, itself included.
    held: usize,
}

/// What the walk remembers.
pub(crate) struct Memory<'a> {
    steps: BTreeMap<Whose, Step<'a>>,
    /// The song steps remembered, by when each was begun.
    begun: BTreeMap<u64, Whose>,
    /// The walk it is lent to, of those that share it.
    lent: usize,
    /// How many song steps have been begun, counted round past the most a `u64`
    /// holds.
    count: u64,
    /// How much it holds in all.
    held: usize,
    /// The most it holds.
    most: usize,
    /// The most it has held at once.
    #[cfg(test)]
    peak: usize,
}

impl Default for Memory<'_> {
    fn default() -> Self {
        Self::holding(MOST_HELD)
    }
}

/// How much a reading of notes holds: itself, each note and each lock.
fn notes_held(notes: &[Sounding<'_>]) -> usize {
    let locks: usize = notes.iter().map(|note| note.locks.len()).sum();
    1 + notes.len() + locks
}

impl<'a> Memory<'a> {
    /// A memory that holds no more than `most`.
    pub(crate) fn holding(most: usize) -> Self {
        Self {
            steps: BTreeMap::new(),
            begun: BTreeMap::new(),
            lent: 0,
            count: 0,
            held: 0,
            most,
            #[cfg(test)]
            peak: 0,
        }
    }

    /// How much it holds, counted as [`MOST_HELD`] counts.
    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        self.held
    }

    /// The most it has held at once.
    #[cfg(test)]
    pub(crate) fn peak(&self) -> usize {
        self.peak
    }

    /// Lends it to another of the walks that share it, which recalls only what it kept
    /// itself.
    pub(crate) fn lend(&mut self, walk: usize) {
        self.lent = walk;
    }

    /// Forgets everything.
    pub(crate) fn forget(&mut self) {
        self.steps.clear();
        self.begun.clear();
        self.held = 0;
    }

    /// What the walk it is lent to keeps at a song step, as it is held apart from the
    /// other walks'.
    fn whose(&self, song_step: Option<u64>) -> Whose {
        (self.lent, song_step)
    }

    pub(crate) fn notes(&self, key: &Remembered) -> Option<&Kept<Box<[Sounding<'a>]>>> {
        let step = self.steps.get(&self.whose(key.song_step()))?;
        step.notes.get(key)
    }

    pub(crate) fn hits(&self, key: &Remembered) -> Option<&Kept<Box<[Hit]>>> {
        let step = self.steps.get(&self.whose(key.song_step()))?;
        step.hits.get(key)
    }

    pub(crate) fn setting(
        &self,
        node: NodeId,
        param: NodeParam,
        song_step: Option<u64>,
    ) -> Option<&Kept<f32>> {
        let step = self.steps.get(&self.whose(song_step))?;
        step.settings.get(&(node, param))
    }

    pub(crate) fn keep_notes(&mut self, key: Remembered, kept: Kept<Box<[Sounding<'a>]>>) {
        let held = notes_held(&kept.read);
        self.keep(key.song_step(), held, |step| {
            let replaced = step.notes.insert(key, kept);
            replaced.map_or(0, |old| notes_held(&old.read))
        });
    }

    pub(crate) fn keep_hits(&mut self, key: Remembered, kept: Kept<Box<[Hit]>>) {
        let held = 1 + kept.read.len();
        self.keep(key.song_step(), held, |step| {
            let replaced = step.hits.insert(key, kept);
            replaced.map_or(0, |old| 1 + old.read.len())
        });
    }

    pub(crate) fn keep_setting(
        &mut self,
        (node, param): (NodeId, NodeParam),
        song_step: Option<u64>,
        kept: Kept<f32>,
    ) {
        self.keep(song_step, 1, |step| {
            let replaced = step.settings.insert((node, param), kept);
            replaced.map_or(0, |_| 1)
        });
    }

    /// Keeps something that holds `held` at a song step, forgetting the song steps
    /// begun first until there is room for it. `put` keeps it, and says how much what
    /// it replaced held. Nothing is kept, and nothing forgotten for it, that could not
    /// fit were everything else forgotten.
    fn keep(
        &mut self,
        song_step: Option<u64>,
        held: usize,
        put: impl FnOnce(&mut Step<'a>) -> usize,
    ) {
        // Alone, it holds itself and its song step.
        if held >= self.most {
            return;
        }
        let song_step = self.whose(song_step);
        loop {
            let begun = self.steps.contains_key(&song_step);
            let needed = held + usize::from(!begun);
            if self.held + needed <= self.most {
                break;
            }
            let Some((_, first)) = self.begun.pop_first() else {
                return;
            };
            if let Some(forgotten) = self.steps.remove(&first) {
                self.held -= forgotten.held;
            }
        }
        let step = self.steps.entry(song_step).or_insert_with(|| {
            let begun = self.count;
            self.count = begun.wrapping_add(1);
            self.begun.insert(begun, song_step);
            self.held += 1;
            Step {
                held: 1,
                ..Step::default()
            }
        });
        let replaced = put(step);
        step.held = step.held + held - replaced;
        self.held = self.held + held - replaced;
        #[cfg(test)]
        {
            self.peak = self.peak.max(self.held);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    /// The most bytes one of the things [`MOST_HELD`] counts takes where it is kept.
    const HELD_BYTES: usize = 1 << 10;

    /// The bytes a hash table of these takes for each it holds, at most: a slot and its
    /// byte of control, in a table at least a quarter full, and the table's sixteen
    /// bytes of control past its slots.
    fn slot<K, V>() -> usize {
        4 * (size_of::<(K, V)>() + 1) + 16
    }

    /// The bytes an ordered table of these takes for each it holds, at most: its share
    /// of nodes at least five in eleven full, with the node's own count and links.
    fn ordered<K, V>() -> usize {
        3 * size_of::<(K, V)>() + 64
    }

    /// Keeps a setting of node `node` at a song step.
    fn keep(memory: &mut Memory<'_>, node: u64, song_step: Option<u64>) {
        let node = NodeId::new(node).unwrap();
        let kept = Kept {
            read: 0.5,
            cost: 1,
            reach: 0,
        };
        memory.keep_setting((node, NodeParam::Transpose), song_step, kept);
    }

    fn kept(memory: &Memory<'_>, node: u64, song_step: Option<u64>) -> bool {
        let node = NodeId::new(node).unwrap();
        memory
            .setting(node, NodeParam::Transpose, song_step)
            .is_some()
    }

    #[test]
    fn what_is_kept_never_holds_more_than_its_most_and_the_steps_begun_first_go_first() {
        // A song step and a setting at it hold two: ten hold five steps.
        let mut memory = Memory::holding(10);
        for step in 0..20 {
            keep(&mut memory, 1, Some(step));
            assert!(memory.held() <= 10);
        }
        assert_eq!((memory.held(), memory.peak()), (10, 10));
        assert!(!kept(&memory, 1, Some(14)) && kept(&memory, 1, Some(15)));
        // More at a step remembered: the step begun first goes to make room.
        keep(&mut memory, 2, Some(17));
        assert!(!kept(&memory, 1, Some(15)) && kept(&memory, 1, Some(16)));
        assert_eq!((memory.held(), kept(&memory, 2, Some(17))), (9, true));
        // Kept again, a setting holds what it did.
        keep(&mut memory, 1, Some(17));
        assert_eq!(memory.held(), 9);
        // Apart from the song is a step of its own.
        keep(&mut memory, 1, None);
        assert!(!kept(&memory, 1, Some(16)) && kept(&memory, 1, None));
        assert_eq!(memory.held(), 9);
        memory.forget();
        assert_eq!(memory.held(), 0);
    }

    #[test]
    fn what_could_not_fit_were_everything_else_forgotten_is_not_kept_and_forgets_nothing() {
        let mut memory = Memory::holding(1);
        keep(&mut memory, 1, Some(0));
        assert_eq!((memory.held(), kept(&memory, 1, Some(0))), (0, false));
        // Two settings at a song step hold three, which fit.
        use crate::fixture::{degree, key, n, notes, song};
        use crate::walk::{remembered, Walk};
        use cadence_music::scale::Scale;
        use cadence_sound::filter_grooves::GrooveBank;
        let project = song([(1, notes(1, &[(0, degree(1))]))]);
        let grooves = GrooveBank::empty();
        let walk = Walk::new(project.parts(), &grooves);
        let (seat, key) = (walk.alone(), key(60, Scale::MAJOR));
        let note = Sounding {
            offset: cadence_music::note::Offset::START,
            tones: degree(1).tones,
            key: &key,
            locks: Vec::new(),
        };
        let reading = |count: usize| Kept {
            read: vec![note.clone(); count].into_boxed_slice(),
            cost: 1,
            reach: 0,
        };
        let mut memory = Memory::holding(3);
        keep(&mut memory, 1, Some(0));
        keep(&mut memory, 2, Some(0));
        assert_eq!(memory.held(), 3);
        // A reading of two notes holds three, and four with its step apart from the
        // song: it is not kept, and the settings stay.
        memory.keep_notes(remembered(n(1), 0, &seat), reading(2));
        assert_eq!(memory.held(), 3);
        assert!(kept(&memory, 1, Some(0)) && kept(&memory, 2, Some(0)));
        assert!(memory.notes(&remembered(n(1), 0, &seat)).is_none());
        // A reading of one note fits once the song step begun first is forgotten.
        memory.keep_notes(remembered(n(1), 0, &seat), reading(1));
        assert_eq!(memory.held(), 3);
        assert!(!kept(&memory, 1, Some(0)));
        assert!(memory.notes(&remembered(n(1), 0, &seat)).is_some());
    }

    #[test]
    fn the_walks_that_share_a_memory_each_recall_only_what_they_kept() {
        let mut memory = Memory::holding(4);
        keep(&mut memory, 1, Some(0));
        memory.lend(1);
        assert!(!kept(&memory, 1, Some(0)));
        keep(&mut memory, 2, Some(0));
        // Both are held, each step apart: the whole memory holds no more than its most.
        assert_eq!(memory.held(), 4);
        keep(&mut memory, 3, Some(0));
        assert_eq!(memory.held(), 3);
        memory.lend(0);
        assert!(!kept(&memory, 1, Some(0)) && !kept(&memory, 2, Some(0)));
        memory.lend(1);
        assert!(kept(&memory, 2, Some(0)) && kept(&memory, 3, Some(0)));
    }

    #[test]
    fn the_walks_that_share_a_memory_each_recall_only_the_notes_and_hits_they_kept() {
        use crate::fixture::{degree, key, n, notes, song};
        use crate::stream::Hit;
        use crate::walk::{remembered, Walk};
        use cadence_music::scale::Scale;
        use cadence_sound::filter_grooves::GrooveBank;
        let project = song([(1, notes(1, &[(0, degree(1))]))]);
        let grooves = GrooveBank::empty();
        let walk = Walk::new(project.parts(), &grooves);
        let (seat, key) = (walk.alone(), key(60, Scale::MAJOR));
        let note = Sounding {
            offset: cadence_music::note::Offset::START,
            tones: degree(1).tones,
            key: &key,
            locks: Vec::new(),
        };
        let at = remembered(n(1), 0, &seat);
        let mut memory = Memory::holding(MOST_HELD);
        let read = Box::from([note]);
        memory.keep_notes(
            at,
            Kept {
                read,
                cost: 1,
                reach: 0,
            },
        );
        let read = Box::from([Hit::ON_THE_STEP]);
        memory.keep_hits(
            at,
            Kept {
                read,
                cost: 1,
                reach: 0,
            },
        );
        memory.lend(1);
        assert!(memory.notes(&at).is_none() && memory.hits(&at).is_none());
        memory.lend(0);
        assert!(memory.notes(&at).is_some() && memory.hits(&at).is_some());
    }

    #[test]
    fn a_reading_of_notes_holds_one_and_one_for_each_note_and_each_lock_it_keeps() {
        use crate::fixture::{degree, key, n, notes, song};
        use crate::walk::{remembered, Walk};
        use cadence_music::note::Offset;
        use cadence_music::scale::Scale;
        use cadence_sound::filter_grooves::GrooveBank;
        let project = song([(1, notes(1, &[(0, degree(1))]))]);
        let grooves = GrooveBank::empty();
        let walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let key = key(60, Scale::MAJOR);
        let note = |locks: usize| Sounding {
            offset: Offset::START,
            tones: degree(1).tones,
            key: &key,
            locks: vec![(n(2), 0.5); locks],
        };
        let mut memory = Memory::holding(MOST_HELD);
        let read = Box::from([note(0), note(3)]);
        let kept = Kept {
            read,
            cost: 1,
            reach: 0,
        };
        memory.keep_notes(remembered(n(1), 0, &seat), kept);
        // The step apart from the song, the reading, its two notes and three locks.
        assert_eq!(memory.held(), 1 + 1 + 2 + 3);
    }

    #[test]
    fn each_thing_remembered_takes_no_more_than_is_said() {
        let most = [
            size_of::<Sounding<'_>>(),
            size_of::<Hit>(),
            size_of::<(NodeId, f32)>(),
            slot::<Remembered, Kept<Box<[Sounding<'_>]>>>(),
            slot::<Remembered, Kept<Box<[Hit]>>>(),
            slot::<(NodeId, NodeParam), Kept<f32>>(),
            ordered::<Whose, Step<'_>>() + ordered::<u64, Whose>(),
        ];
        for bytes in most {
            assert!(bytes <= HELD_BYTES, "{most:?}");
        }
        assert_eq!(MOST_HELD * HELD_BYTES, 64 << 20);
    }
}
