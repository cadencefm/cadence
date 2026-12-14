//! An item: a stretch of a lane that plays a node, or is silent.

use super::context::VoiceContext;
use cadence_id::{InstanceId, ItemId, LaneId, NodeId};
use cadence_music::event::{validate_note_event, NoteEvent, StepChange, StepCondition};
use cadence_music::tempo::MAX_SONG_STEPS;
use std::collections::HashSet;

/// The most steps a node is read ahead of or behind its clock.
pub const MAX_OFFSET: u32 = 1_048_576;

cadence_notation::define_choice_enum! {
    /// The clock a node is read on.
    #[derive(Default)]
    pub enum Phase [array] {
        /// The song's, so the material keeps its place against the song.
        #[default]
        Song => ("song", "Song"),
        /// Counted from the first step of the instance the item lies in, so every
        /// instance of a section sounds the same.
        Section => ("section", "Section", ["sec"]),
        /// Counted from the item's or the launch's own first step.
        Restart => ("restart", "Restart", ["rst"]),
    }
}

/// Where an item reads the conductor's key, harmony and feel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ContextMode {
    /// At the song step each note sounds at.
    #[default]
    Follow,
    /// In the instance the item lies in, over the item's whole length, pickups and tails
    /// included.
    Own,
    /// In one named instance.
    Instance(InstanceId),
}

/// What a playing item plays and how.
#[derive(Clone, Debug, PartialEq)]
pub struct Play {
    pub node: NodeId,
    pub phase: Phase,
    /// How many steps along its clock the node is read.
    pub offset: i32,
    pub context: ContextMode,
    pub voice: VoiceContext,
    /// Steps of this one item that play something other than the node gives.
    pub exceptions: Vec<StepChange>,
}

impl Play {
    /// The node as it is, on the song's clock.
    pub fn of(node: NodeId) -> Self {
        Self {
            node,
            phase: Phase::Song,
            offset: 0,
            context: ContextMode::Follow,
            voice: VoiceContext::default(),
            exceptions: Vec::new(),
        }
    }

    /// The node as an item of a section plays it: on the section's clock, reading the
    /// conductor in the instance it lies in.
    pub fn in_section(node: NodeId) -> Self {
        Self {
            phase: Phase::Section,
            context: ContextMode::Own,
            ..Self::of(node)
        }
    }
}

/// What an item does with its stretch of the lane.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Play(Play),
    /// Nothing, and nothing written beneath it sounds either.
    Silence,
}

/// What is wrong with an item on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Misplaced {
    /// No steps, or more than a song has.
    Length,
    /// A start further from its sheet's first step than a song is long.
    Start,
    /// An offset past [`MAX_OFFSET`] either way.
    Offset,
    /// An exception past the item's end, a second one for a step, one whose notes
    /// cannot be played, or one that sounds only on some turns.
    Exception { step: u32 },
    /// An exception for a silence, which plays nothing to take exception to.
    Silence,
}

/// One change to an item.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Has it lie on this lane, from this step of its sheet, for this many steps.
    /// Exceptions past its new end are gone.
    Place {
        lane: LaneId,
        start: i32,
        length: u32,
    },
    /// Has it start `skip` steps later and last `length` steps, sounding over the steps
    /// it keeps as it did: a node read from the item's own first step is read as far
    /// along as it was, and an exception stays with the step it changed.
    Trim { skip: u32, length: u32 },
    /// Has it play this, or be silent, in place of what it did.
    What(What),
    /// Has one step play these notes in place of what the node gives, or with `None`
    /// leaves the step to the node. Each note is written at that step.
    Except {
        step: u32,
        events: Option<Vec<NoteEvent>>,
    },
}

/// An item of a sheet. Its start counts from the first step of its sheet: of the song,
/// or of the instance it lies in, where a start before that step is a pickup.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    id: ItemId,
    lane: LaneId,
    start: i32,
    length: u32,
    what: What,
}

impl Item {
    pub fn new(
        id: ItemId,
        lane: LaneId,
        start: i32,
        length: u32,
        what: What,
    ) -> Result<Self, Misplaced> {
        let most = MAX_SONG_STEPS as u32;
        if !(1..=most).contains(&length) {
            return Err(Misplaced::Length);
        }
        if start.unsigned_abs() > most {
            return Err(Misplaced::Start);
        }
        if let What::Play(play) = &what {
            if play.offset.unsigned_abs() > MAX_OFFSET {
                return Err(Misplaced::Offset);
            }
            let mut seen = HashSet::with_capacity(play.exceptions.len());
            let wrong = play.exceptions.iter().find(|change| {
                let playable = change.events.iter().all(|event| {
                    validate_note_event(event).is_ok() && event.condition == StepCondition::ALWAYS
                });
                change.step >= length || !seen.insert(change.step) || !playable
            });
            if let Some(change) = wrong {
                return Err(Misplaced::Exception { step: change.step });
            }
        }
        Ok(Self {
            id,
            lane,
            start,
            length,
            what,
        })
    }

    pub fn id(&self) -> ItemId {
        self.id
    }

    pub fn lane(&self) -> LaneId {
        self.lane
    }

    pub fn start(&self) -> i32 {
        self.start
    }

    pub fn length(&self) -> u32 {
        self.length
    }

    /// The step after its last.
    pub fn end(&self) -> i32 {
        self.start + self.length as i32
    }

    pub fn what(&self) -> &What {
        &self.what
    }

    /// What it plays, unless it is a silence.
    pub fn play(&self) -> Option<&Play> {
        match &self.what {
            What::Play(play) => Some(play),
            What::Silence => None,
        }
    }

    /// What it plays with, to set, unless it is a silence.
    pub(super) fn voice_mut(&mut self) -> Option<&mut VoiceContext> {
        match &mut self.what {
            What::Play(play) => Some(&mut play.voice),
            What::Silence => None,
        }
    }

    pub fn is_silence(&self) -> bool {
        matches!(self.what, What::Silence)
    }

    /// Its parts, to make another item of.
    pub fn into_parts(self) -> (ItemId, LaneId, i32, u32, What) {
        (self.id, self.lane, self.start, self.length, self.what)
    }

    /// Whether the two lie over each other on one lane.
    pub fn overlaps(&self, other: &Self) -> bool {
        self.lane == other.lane && self.start < other.end() && other.start < self.end()
    }

    /// Makes one change, or refuses it and stays as it was.
    pub fn apply(&mut self, edit: Edit) -> Result<(), Misplaced> {
        let (id, mut lane, mut start, mut length, mut what) = self.clone().into_parts();
        match edit {
            Edit::Place {
                lane: on,
                start: from,
                length: steps,
            } => {
                (lane, start, length) = (on, from, steps);
                if let What::Play(play) = &mut what {
                    play.exceptions.retain(|change| change.step < length);
                }
            }
            Edit::Trim { skip, length: kept } => {
                let fits = skip.checked_add(kept).is_some_and(|end| end <= length);
                if !fits {
                    return Err(Misplaced::Length);
                }
                (start, length) = (start + skip as i32, kept);
                if let What::Play(play) = &mut what {
                    if play.phase == Phase::Restart {
                        play.offset += skip as i32;
                    }
                    let mut exceptions = Vec::new();
                    for change in std::mem::take(&mut play.exceptions) {
                        if (skip..skip + kept).contains(&change.step) {
                            let step = change.step - skip;
                            StepChange::write(&mut exceptions, step, Some(change.events));
                        }
                    }
                    play.exceptions = exceptions;
                }
            }
            Edit::What(other) => what = other,
            Edit::Except { step, events } => {
                let What::Play(play) = &mut what else {
                    return Err(Misplaced::Silence);
                };
                StepChange::write(&mut play.exceptions, step, events);
            }
        }
        *self = Self::new(id, lane, start, length, what)?;
        Ok(())
    }

    /// The node it plays, to have it play another.
    pub(super) fn node_mut(&mut self) -> Option<&mut NodeId> {
        match &mut self.what {
            What::Play(play) => Some(&mut play.node),
            What::Silence => None,
        }
    }

    /// Stops reading the conductor in `instance`, reading it where each note sounds.
    pub(super) fn forget_instance(&mut self, instance: InstanceId) {
        if let What::Play(play) = &mut self.what {
            if play.context == ContextMode::Instance(instance) {
                play.context = ContextMode::Follow;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_id::id;
    use cadence_music::event::NoteEvent;

    const ITEM: ItemId = id!(ItemId(1));
    const LANE: LaneId = id!(LaneId(1));
    const NODE: NodeId = id!(NodeId(1));

    fn playing(start: i32, length: u32, play: Play) -> Result<Item, Misplaced> {
        Item::new(ITEM, LANE, start, length, What::Play(play))
    }

    #[test]
    fn an_item_has_a_length_and_a_start_a_song_could_hold() {
        let most = MAX_SONG_STEPS as u32;
        let item = playing(-4, 16, Play::of(NODE)).unwrap();
        assert_eq!((item.start(), item.length(), item.end()), (-4, 16, 12));
        assert!(item.play().is_some() && !item.is_silence());
        assert_eq!(playing(0, 0, Play::of(NODE)), Err(Misplaced::Length));
        assert_eq!(playing(0, most + 1, Play::of(NODE)), Err(Misplaced::Length));
        assert_eq!(
            playing(-(most as i32) - 1, 1, Play::of(NODE)),
            Err(Misplaced::Start)
        );
        let silence = Item::new(ITEM, LANE, 0, most, What::Silence).unwrap();
        assert!(silence.is_silence() && silence.play().is_none());
        let far = Play {
            offset: MAX_OFFSET as i32 + 1,
            ..Play::of(NODE)
        };
        assert_eq!(playing(0, 16, far), Err(Misplaced::Offset));
    }

    #[test]
    fn an_exception_changes_one_step_of_its_item_once_every_time_round() {
        let with = |exceptions: Vec<StepChange>| {
            playing(
                0,
                16,
                Play {
                    exceptions,
                    ..Play::of(NODE)
                },
            )
        };
        let note = |step| StepChange {
            step,
            events: vec![NoteEvent::degree(step, 2)],
        };
        assert!(with(vec![note(0), StepChange::rest(15)]).is_ok());
        assert_eq!(with(vec![note(16)]), Err(Misplaced::Exception { step: 16 }));
        assert_eq!(
            with(vec![note(3), StepChange::rest(3)]),
            Err(Misplaced::Exception { step: 3 })
        );
        let sometimes = StepChange {
            step: 2,
            events: vec![NoteEvent::degree(2, 0).with_condition(StepCondition::new(1, 2).unwrap())],
        };
        assert_eq!(with(vec![sometimes]), Err(Misplaced::Exception { step: 2 }));
    }

    #[test]
    fn a_trimmed_item_sounds_over_the_steps_it_keeps_as_it_did() {
        let note = |step| StepChange {
            step,
            events: vec![NoteEvent::degree(step, 2)],
        };
        let play = |phase| Play {
            phase,
            offset: 3,
            exceptions: vec![note(1), note(5), StepChange::rest(9)],
            ..Play::of(NODE)
        };
        let trimmed = |phase| {
            let mut item = playing(8, 16, play(phase)).unwrap();
            item.apply(Edit::Trim { skip: 4, length: 4 }).unwrap();
            item
        };
        // The node read from the item's own start is read four steps further along.
        let restarted = trimmed(Phase::Restart);
        assert_eq!((restarted.start(), restarted.length()), (12, 4));
        let kept = restarted.play().unwrap();
        assert_eq!(kept.offset, 7);
        assert_eq!(kept.exceptions, [note(1)]);
        // A node read on the song's clock or the section's is read where it was.
        assert_eq!(trimmed(Phase::Song).play().unwrap().offset, 3);
        assert_eq!(trimmed(Phase::Section).play().unwrap().offset, 3);

        let mut item = playing(8, 16, play(Phase::Song)).unwrap();
        let before = item.clone();
        let past = Edit::Trim { skip: 8, length: 9 };
        assert_eq!(item.apply(past), Err(Misplaced::Length));
        let none = Edit::Trim { skip: 4, length: 0 };
        assert_eq!(item.apply(none), Err(Misplaced::Length));
        assert_eq!(item, before);
        let mut silence = Item::new(ITEM, LANE, 0, 16, What::Silence).unwrap();
        assert_eq!(silence.apply(Edit::Trim { skip: 8, length: 8 }), Ok(()));
        assert_eq!((silence.start(), silence.length()), (8, 8));
    }

    #[test]
    fn items_overlap_only_on_one_lane() {
        let at = |lane, start, length| Item::new(ITEM, lane, start, length, What::Silence).unwrap();
        let other = id!(LaneId(2));
        assert!(at(LANE, 0, 8).overlaps(&at(LANE, 7, 4)));
        assert!(!at(LANE, 0, 8).overlaps(&at(LANE, 8, 4)));
        assert!(!at(LANE, 0, 8).overlaps(&at(other, 0, 8)));
        assert!(at(LANE, -4, 8).overlaps(&at(LANE, 0, 1)));
    }
}
