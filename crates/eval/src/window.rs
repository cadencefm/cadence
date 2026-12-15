//! A window of a live transport compiled: what is heard over a stretch of transport
//! steps while a song is played by hand.
//!
//! A window is read passage by passage. A passage is the song as it stands from one
//! transport step until the next passage begins: where its timeline has the song, what
//! is launched over its lanes, which lanes are heard and what hands hold. A change that
//! waits for a boundary begins a passage there, so the steps before it are played as
//! the song was.
//!
//! On a lane with a launch only the launch plays. Any other lane plays what is written
//! for it where the timeline has the song, and nothing where there is no timeline or
//! the song has run out. A launch's clock runs on past the end of a song that does not
//! loop, while the tempo and everything of the sound stay as they were at the song's
//! last step.
//!
//! A window has one mixer, the first passage's, and the first passage says which racks
//! are heard: the sound is as it is now, whatever a later passage holds.
//!
//! What is launched or auditioned is read as notes. A window with one that is not in
//! the song of each of its passages, or does not yield notes there, is refused as a
//! reading of it would be.

use crate::driven::Moment;
use crate::memory::MOST_HELD;
use crate::played::{At, Played};
use crate::song::{Player, Uncompiled, Unplayed};
use crate::sound::{sound, Readers};
use crate::walk::{Unread, Walk};
use cadence_dsp::tempo::Bpm;
use cadence_id::{LaneId, NodeId, RackId};
use cadence_model::address::Target;
use cadence_model::arrangement::lane::Launch;
use cadence_model::material::kind::Kind;
use cadence_model::project::Parts;
use cadence_playback::score::{Builder, Score, Span, Start, Tempo};
use cadence_playback::sound::Sound;
use cadence_playback::timeline::Segment;
use cadence_sound::filter_grooves::GrooveBank;
use cadence_sound::mixer::LiveFlags;
use std::num::{NonZeroU32, NonZeroUsize};
use std::ops::Range;

/// Whether a node can be launched over a lane or auditioned on a rack in a song: it is
/// there, and it yields notes. Refused as a reading of it would be.
fn playable(song: Parts<'_>, node: NodeId) -> Result<(), Unread> {
    match song.nodes.resolve(node)?.kind {
        Kind::Notes => Ok(()),
        _ => Err(Unread::Kind(node)),
    }
}

/// A node a lane was made to play by hand, in the place of what is written for the
/// lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Launched {
    pub lane: LaneId,
    pub launch: Launch,
    /// The transport step it plays from. Before it the lane is silent.
    pub since: u64,
}

/// A node heard for itself on a rack, round and round, in the place of whatever the
/// lanes play on that rack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Audition {
    pub node: NodeId,
    pub rack: RackId,
    /// The transport step it plays from.
    pub since: u64,
    /// How many steps of the node go round.
    pub length: NonZeroU32,
    /// Whether nothing else is heard, as when the transport stands still: no lane
    /// plays, nothing moves the sound, and no rack is muted.
    pub alone: bool,
}

/// What a window plays from one transport step until its next passage begins.
#[derive(Clone, Copy, Debug)]
pub struct Passage<'a> {
    /// The song. Of its mixer nothing is read but in the passage a window begins with.
    pub song: Parts<'a>,
    /// Which lanes are heard. Which racks are is read only of the passage a window
    /// begins with.
    pub flags: &'a LiveFlags,
    pub launched: &'a [Launched],
    /// Where the song is. With none, and before it begins, nothing written for a lane
    /// plays and the transport step is read as the song's.
    pub timeline: Option<Segment>,
    /// Where along its dial a hand holds each target, the last said first to count.
    pub held: &'a [(Target, f32)],
}

/// Where a note a window sounds came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Origin {
    /// The transport step it is written on. The feel may play it so late that it
    /// starts in the step after.
    step: u64,
    rack: RackId,
    /// None for a node auditioned.
    lane: Option<LaneId>,
}

/// A stretch of a live transport and what is heard over it.
#[derive(Clone, Copy, Debug)]
pub struct Window<'a> {
    /// The transport step it begins at.
    pub from: u64,
    /// How many transport steps it covers. Each is held in the slot its number falls
    /// on when counted round the window.
    pub steps: usize,
    /// What is heard from its first step.
    pub now: Passage<'a>,
    /// Each passage that begins after its first step, with the transport step it begins
    /// at, in the order they begin. At each step the last of those begun by it is
    /// heard, so one that another beginning at the same step replaces is never heard,
    /// nor is one beginning at the window's end or after, and neither is read. One
    /// given as beginning sooner than a passage before it begins with that one.
    pub later: &'a [(u64, Passage<'a>)],
    pub audition: Option<Audition>,
    pub grooves: &'a GrooveBank,
}

/// A stretch of a live transport of any length, read back as the passages heard over
/// it: a take played again.
#[derive(Clone, Copy, Debug)]
pub struct Run<'a> {
    /// The transport step it begins at.
    pub from: u64,
    pub steps: u64,
    /// What is heard from its first step.
    pub now: Passage<'a>,
    /// Each passage that begins later, with the transport step it begins at, in the
    /// order they begin, heard as a window's later passages are.
    pub later: &'a [(u64, Passage<'a>)],
    pub grooves: &'a GrooveBank,
}

impl<'a> Run<'a> {
    /// The windows that cover the run end to end, none of more than `most` steps. A
    /// window has one mixer and one say on which racks are heard, so a new one begins
    /// with each passage that brings another of either, and otherwise where the one
    /// before is full.
    pub fn windows(&self, most: NonZeroUsize) -> Vec<Window<'a>> {
        let end = self.from.saturating_add(self.steps);
        let most = u64::try_from(most.get()).unwrap_or(u64::MAX);
        let mut heard = heard_later(self.from, end, self.later).peekable();
        // The passage heard at a window's first step, and where those after it begin
        // in `later`.
        let (mut now, mut after) = (&self.now, 0);
        let mut from = self.from;
        let mut windows = Vec::new();
        while from < end {
            if let Some((_, index, passage)) = heard.next_if(|(steps, ..)| steps.start <= from) {
                (now, after) = (passage, index + 1);
            }
            let full = from.saturating_add(most).min(end);
            // Every passage heard before the window is full is in it, up to the first
            // that brings another mixer or other racks, which begins the next window.
            let (mut until, mut last, mut next) = (full, after, None);
            while let Some((steps, index, passage)) =
                heard.next_if(|(steps, ..)| steps.start < full)
            {
                if !now.holds(passage, self.grooves) {
                    until = steps.start;
                    next = Some((passage, index + 1));
                    break;
                }
                last = index + 1;
            }
            windows.push(Window {
                from,
                // No longer than `most`, which is a `usize`.
                steps: usize::try_from(until - from).unwrap_or(usize::MAX),
                now: *now,
                later: self.later.get(after..last).unwrap_or_default(),
                audition: None,
                grooves: self.grooves,
            });
            from = until;
            // What is heard where the next window begins: the passage that ends this
            // one, or else the last of this one, which goes on into it.
            (now, after) = match (next, last.checked_sub(1).and_then(|at| self.later.get(at))) {
                (Some(next), _) => next,
                (None, Some((_, passage))) if last > after => (passage, last),
                (None, _) => (now, after),
            };
        }
        windows
    }
}

/// The passages of `later` heard after `from`, the first step of the passage they
/// follow, and before `end`, each with the steps it is heard over and where it is in
/// `later`. Each begins where it is given as beginning, but no sooner than the step
/// after `from` or the passage before it, and is heard until the next begins: one that
/// the next replaces at the step it begins is never heard, nor is one that begins at
/// `end` or after.
fn heard_later<'p, 'a>(
    from: u64,
    end: u64,
    later: &'p [(u64, Passage<'a>)],
) -> impl Iterator<Item = (Range<u64>, usize, &'p Passage<'a>)> + Clone {
    let first = from.saturating_add(1).min(end);
    let begins = later.iter().scan(first, move |begun, (at, _)| {
        *begun = (*at).max(*begun).min(end);
        Some(*begun)
    });
    let until = begins.clone().skip(1).chain(std::iter::once(end));
    let passages = later.iter().map(|(_, passage)| passage);
    let heard = begins.zip(until).zip(passages).enumerate();
    heard.filter_map(|(index, ((begins, until), passage))| {
        (begins < until).then_some((begins..until, index, passage))
    })
}

/// Where the song is at a transport step of a passage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reached {
    /// The song step heard: none with no timeline, and none past the end of a song
    /// that does not loop.
    heard: Option<u64>,
    /// The song step a clock that follows the song reads.
    onward: u64,
    /// The song step the song's own settings are read at.
    held: u64,
}

/// Whether a song as it is about to be can wait for a boundary, to be heard as a later
/// passage of a window that begins with the song as it is. It can when everything a
/// window has one of is the same in both, which is the mixer and what each of its
/// filters follows. A change to either is heard from a window's first step, or not
/// until a window begins with it.
pub fn waits(now: Parts<'_>, next: Parts<'_>, grooves: &GrooveBank) -> bool {
    if same(now, next) {
        return true;
    }
    if now.mixer != next.mixer {
        return false;
    }
    let (mut was, mut will) = (Walk::new(now, grooves), Walk::new(next, grooves));
    let mut followed = now.mixer.followed();
    followed.all(|(_, node)| was.pattern(node) == will.pattern(node))
}

/// Whether two readings of a song are of one song as it stands, part for part.
fn same(one: Parts<'_>, other: Parts<'_>) -> bool {
    std::ptr::eq(one.song, other.song)
        && std::ptr::eq(one.nodes, other.nodes)
        && std::ptr::eq(one.mixer, other.mixer)
        && std::ptr::eq(one.arrangement, other.arrangement)
        && std::ptr::eq(one.modulations, other.modulations)
        && std::ptr::eq(one.macros, other.macros)
}

impl Passage<'_> {
    /// Whether a window that begins with this passage can have `next` as a later one:
    /// its song can wait, and the same racks are heard.
    fn holds(&self, next: &Passage<'_>, grooves: &GrooveBank) -> bool {
        self.flags.same_racks(next.flags) && waits(self.song, next.song, grooves)
    }

    /// Where a song of `length` steps is at a transport step.
    fn reached(&self, step: u64, length: u64) -> Reached {
        let unplaced = Reached {
            heard: None,
            onward: step,
            held: step,
        };
        let Some(timeline) = self.timeline else {
            return unplaced;
        };
        let onward = timeline.song_step_onward(step, length);
        let held = timeline.song_step_held(step, length);
        match onward.zip(held) {
            Some((onward, held)) => Reached {
                heard: timeline.song_step(step, length),
                onward,
                held,
            },
            None => unplaced,
        }
    }
}

impl Launched {
    /// Where the launched node and the song are at a transport step. None before the
    /// launch plays.
    fn at(&self, song: Parts<'_>, reached: Reached, step: u64) -> Option<At> {
        let played = i64::try_from(step.checked_sub(self.since)?).ok()?;
        let song_step = i64::try_from(reached.onward).ok()?;
        let within = song.scope_at(reached.onward).within();
        let origin = within.map_or(0, |placed| i64::from(placed.start()));
        let on_clock = self.launch.phase.reads(song_step, origin, played);
        Some(At {
            node_step: on_clock + i64::from(self.launch.offset),
            song_step: reached.onward,
        })
    }
}

impl<'a> Window<'a> {
    /// The transport step after its last.
    fn end(&self) -> u64 {
        self.from.saturating_add(self.steps as u64)
    }

    /// The slot a transport step is held in.
    fn slot(&self, step: u64) -> usize {
        (step % (self.steps.max(1) as u64)) as usize
    }

    /// The passages it is heard as, in order, each with the transport steps it is
    /// heard over: what is heard from its first step, then each later one that is
    /// heard. They begin at different steps of it, so there are no more of them than
    /// it has steps, or one where it has none.
    fn passages(&self) -> impl Iterator<Item = (Range<u64>, &Passage<'a>)> {
        let later = heard_later(self.from, self.end(), self.later);
        let first = later
            .clone()
            .next()
            .map_or(self.end(), |(steps, ..)| steps.start);
        let later = later.map(|(steps, _, passage)| (steps, passage));
        std::iter::once((self.from..first, &self.now)).chain(later)
    }

    /// Whether only its audition is heard.
    fn alone(&self) -> bool {
        self.audition.is_some_and(|audition| audition.alone)
    }

    /// A walk for each passage, in order, all reading the mixer of the first.
    fn walks(&self) -> (Walk<'a>, Vec<Walk<'a>>) {
        let mixer = self.now.song.mixer;
        let walk = |passage: &Passage<'a>| {
            let song = Parts {
                mixer,
                ..passage.song
            };
            Walk::holding(song, self.grooves, passage.held)
        };
        let later = self.passages().skip(1).map(|(_, passage)| walk(passage));
        (walk(&self.now), later.collect())
    }

    /// The transport step playback stops at by itself: where the song of a passage
    /// that ends by stopping runs out while that passage is still the one heard, or at
    /// the window's end for the last.
    fn stop_at(&self) -> Option<u64> {
        self.passages().find_map(|(steps, passage)| {
            let stop = passage.timeline?.stop_at(passage.song.steps())?;
            let stop = stop.max(steps.start);
            let heard = stop < steps.end || stop == steps.end && stop == self.end();
            heard.then_some(stop)
        })
    }

    /// Whether everything launched in each passage, and the audition in every passage,
    /// can be read as notes there. One that cannot is refused at the passage's first
    /// step.
    fn playable(&self) -> Result<(), Unplayed> {
        for (steps, passage) in self.passages() {
            let step = steps.start;
            let unplayed = |by| move |why| Unplayed { by, step, why };
            for launched in passage.launched {
                let by = Player::Lane(launched.lane);
                playable(passage.song, launched.launch.node).map_err(unplayed(by))?;
            }
            if let Some(audition) = self.audition {
                let by = Player::Audition(audition.rack);
                playable(passage.song, audition.node).map_err(unplayed(by))?;
            }
        }
        Ok(())
    }

    /// Every note the window sounds, a transport step at a time: what the lanes of the
    /// passage heard there play, in their order whether launched or not, then the
    /// audition.
    ///
    /// A lane sounds nothing where it is muted or silenced by another's solo, where the
    /// audition has its rack, and where the window's mixer has no instrument for it. A
    /// window with a launch or an audition that cannot be read as notes is refused.
    fn notes(
        &self,
        readers: &mut Readers<'_, 'a>,
        mut each: impl FnMut(Origin, Played) -> Result<(), Uncompiled>,
    ) -> Result<(), Uncompiled> {
        self.playable()?;
        let mixer = self.now.song.mixer;
        let audition = self
            .audition
            .filter(|audition| mixer.instrument(audition.rack).is_some());
        for (index, (steps, passage)) in self.passages().enumerate() {
            for step in steps {
                self.notes_at(step, (index, passage), audition, readers, &mut each)?;
            }
        }
        Ok(())
    }

    /// Every note a passage of the window, the `index`th, sounds at a transport step.
    fn notes_at(
        &self,
        step: u64,
        (index, passage): (usize, &Passage<'a>),
        audition: Option<Audition>,
        readers: &mut Readers<'_, 'a>,
        each: &mut impl FnMut(Origin, Played) -> Result<(), Uncompiled>,
    ) -> Result<(), Uncompiled> {
        let mixer = self.now.song.mixer;
        let walk = readers.of(index);
        let length = walk.steps();
        let reached = passage.reached(step, length);
        let auditioned = audition.filter(|audition| step >= audition.since);
        let lanes = match self.alone() {
            true => &[][..],
            false => passage.song.arrangement.lanes(),
        };
        for lane in lanes {
            let unplayed = |why| Unplayed {
                by: Player::Lane(lane.id),
                step,
                why,
            };
            let taken = auditioned.is_some_and(|audition| audition.rack == lane.rack);
            let silent = !passage.flags.lane_enabled(lane.id);
            if taken || silent || mixer.instrument(lane.rack).is_none() {
                continue;
            }
            let launched = passage
                .launched
                .iter()
                .find(|launched| launched.lane == lane.id);
            let origin = Origin {
                step,
                rack: lane.rack,
                lane: Some(lane.id),
            };
            match launched {
                Some(launched) => {
                    let node = launched.launch.node;
                    let Some(now) = launched.at(passage.song, reached, step) else {
                        continue;
                    };
                    let played = walk.launched(lane, node, now).map_err(unplayed)?;
                    for played in played {
                        each(origin, played)?;
                    }
                }
                None => {
                    let Some(song_step) = reached.heard else {
                        continue;
                    };
                    // A song step is within a song, whose steps a `u32` counts.
                    let Ok(song_step) = u32::try_from(song_step) else {
                        continue;
                    };
                    let played = walk.played(lane, song_step).map_err(unplayed)?;
                    for played in played {
                        each(origin, played.played)?;
                    }
                }
            }
        }
        if let Some(audition) = auditioned {
            let round = u64::from(audition.length.get());
            let node_step = ((step - audition.since) % round) as i64;
            let seat = walk.alone();
            let notes = walk.notes(audition.node, node_step, &seat);
            let notes = notes.map_err(|why| Unplayed {
                by: Player::Audition(audition.rack),
                step,
                why,
            })?;
            for note in notes {
                let origin = Origin {
                    step,
                    rack: audition.rack,
                    lane: None,
                };
                let played = Played {
                    start: Start::on_time(note.offset),
                    tones: note.sounded(),
                    locks: walk.locks(audition.rack, &note),
                    node_step,
                    exception: false,
                };
                each(origin, played)?;
            }
        }
        Ok(())
    }

    /// The tempo each step of the window is played at, and the sound it is played
    /// with.
    fn tempo_and_sound(&self, readers: &mut Readers<'_, 'a>) -> Result<(Tempo, Sound), Uncompiled> {
        let alone = self.alone();
        // The passage each slot is read in, and the song step its settings are read at.
        let mut read = vec![(0, 0); self.steps];
        for (index, (steps, passage)) in self.passages().enumerate() {
            let length = passage.song.steps();
            for step in steps {
                if let Some(slot) = read.get_mut(self.slot(step)) {
                    *slot = (index, passage.reached(step, length).held);
                }
            }
        }

        let flags = match alone {
            true => LiveFlags::default(),
            false => self.now.flags.clone(),
        };
        let moment = |slot: usize| {
            let (passage, held) = read.get(slot).copied().unwrap_or((0, 0));
            match alone {
                true => (passage, Moment::Still),
                false => (passage, Moment::Step(held)),
            }
        };
        let sound = sound(readers, &flags, self.steps, moment)?;
        let tempo = read
            .iter()
            .map(|&(passage, held)| readers.of(passage).tempo(held));
        let tempo: Vec<Bpm> = tempo.collect::<Result<_, _>>()?;
        Ok((Tempo::stepped(self.now.song.song.tempo, tempo), sound))
    }

    /// A score of the window at the tempo and with the sound its songs have now, its
    /// notes left as they were read. It is for a change that leaves every note as it
    /// was: nothing here reads the notes again to find out.
    pub fn resounded(&self, score: &Score) -> Result<Score, Uncompiled> {
        let from = match score.span() {
            Span::Live { from, .. } => Some(from),
            Span::Song { .. } => None,
        };
        if from != Some(self.from) {
            return Err(Uncompiled::Elsewhere);
        }
        let (mut first, mut later) = self.walks();
        let mut readers = Readers::sharing(&mut first, &mut later, MOST_HELD);
        let (tempo, sound) = self.tempo_and_sound(&mut readers)?;
        Ok(score.played_with(tempo, sound)?)
    }

    /// The window as a score.
    pub fn compile(&self) -> Result<Score, Uncompiled> {
        self.compiled(MOST_HELD)
    }

    /// The window as a score, read remembering no more than `most` in all.
    fn compiled(&self, most: usize) -> Result<Score, Uncompiled> {
        let (mut first, mut later) = self.walks();
        let mut readers = Readers::sharing(&mut first, &mut later, most);
        self.compiled_by(&mut readers)
    }

    /// The window as a score, read by these.
    fn compiled_by(&self, readers: &mut Readers<'_, 'a>) -> Result<Score, Uncompiled> {
        let (tempo, sound) = self.tempo_and_sound(readers)?;
        let span = Span::Live {
            from: self.from,
            stop_at: self.stop_at().filter(|_| !self.alone()),
        };
        let mut lanes: Vec<LaneId> = Vec::new();
        for (_, passage) in self.passages() {
            for lane in passage.song.arrangement.lanes() {
                if !lanes.contains(&lane.id) {
                    lanes.push(lane.id);
                }
            }
        }
        let mut builder = Builder::new(span, self.steps, tempo, sound, lanes)?;
        self.notes(readers, |origin, played: Played| {
            let Origin { rack, lane, step } = origin;
            let Played { start, tones, .. } = played;
            let slot = self.slot(step);
            let played = builder.play(slot, rack, lane, start, tones, &played.locks);
            played.map_err(Uncompiled::played_at(step))
        })?;
        Ok(builder.finish()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{
        at, band, curve, degree, degrees, item, item_id, n, node, notes, stage, LANE, RACK,
    };
    use cadence_id::id;
    use cadence_model::address::Address;
    use cadence_model::arrangement::context::ConductorParam;
    use cadence_model::arrangement::item::{Edit as Change, Item, Phase, Play, What};
    use cadence_model::arrangement::lane::Lane;
    use cadence_model::arrangement::param::ContextParam;
    use cadence_model::arrangement::section::{Setting, SettingsRef};
    use cadence_model::arrangement::{Edit as Arrange, SheetRef};
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::material::transform::{ControlName, Transform};
    use cadence_model::project::{Edit, Project};
    use cadence_model::song;
    use cadence_music::curve::ValueMode;
    use cadence_music::time::EndRule;
    use cadence_notation::name;
    use cadence_sound::control::InstrumentParam;
    use cadence_sound::instrument::{Instrument, RackParam};
    use cadence_sound::mixer::{self, Rack};

    /// A band whose lane plays, over the whole song, a node that goes round four
    /// steps: notes 60, 62, 64 and 65. A second node is note 67 on every step.
    fn round() -> Project {
        let steps = [degree(1), degree(2), degree(3), degree(4)];
        let steps: Vec<_> = (0..).zip(steps).collect();
        let nodes = [(1, notes(4, &steps)), (2, notes(1, &[(0, degree(5))]))];
        let made = band(nodes).edited([item(1, Play::of(n(1)), 0, 256)]);
        made.unwrap()
    }

    fn ending(project: &Project, end: EndRule) -> Project {
        project.edited([Edit::Song(song::Edit::End(end))]).unwrap()
    }

    /// The song played from its first step at transport step 0, with nothing launched
    /// and nothing held.
    fn playing<'a>(project: &'a Project, flags: &'a LiveFlags) -> Passage<'a> {
        let song = project.parts();
        Passage {
            song,
            flags,
            launched: &[],
            timeline: Some(Segment::new(0, 0, None, song.song.end)),
            held: &[],
        }
    }

    fn window<'a>(from: u64, now: Passage<'a>, grooves: &'a GrooveBank) -> Window<'a> {
        Window {
            from,
            steps: 8,
            now,
            later: &[],
            audition: None,
            grooves,
        }
    }

    /// The note sounded in each slot of a window of eight steps, where one is.
    /// Everything of each event of a slot: its rack, its lane, when it starts, its
    /// tones and its locks.
    fn heard_in(score: &Score, slot: usize) -> Vec<Heard> {
        let events = score.events_in(slot).map(|event| {
            let (rack, lane) = (event.rack(), event.lane());
            let locks = event.locks().to_vec();
            (rack, lane, event.start(), *event.tones(), locks)
        });
        events.collect()
    }

    type Heard = (
        cadence_playback::sound::Slot,
        Option<LaneId>,
        cadence_playback::score::Start,
        cadence_playback::score::Sounded,
        Vec<cadence_playback::score::Lock>,
    );

    fn sounded(window: &Window<'_>) -> [Option<u8>; 8] {
        let score = window.compile().expect("the window compiles");
        std::array::from_fn(|slot| {
            let mut events = score.events_in(slot);
            assert!(
                events.len() <= 1,
                "one lane and one audition never both sound"
            );
            events.next().map(|event| event.tones().lead().pitch.get())
        })
    }

    fn launched(phase: Phase, offset: i32, since: u64) -> [Launched; 1] {
        let launch = Launch {
            node: n(1),
            phase,
            offset,
        };
        [Launched {
            lane: LANE,
            launch,
            since,
        }]
    }

    /// A song with a section laid twice, whose sheet has a pickup and a silence over
    /// what the song writes, a harmony the degrees follow, a feel, and an instance
    /// that plays slower and in its own harmony.
    fn arranged() -> Project {
        let (section, second) = (id!(SectionId(1)), id!(InstanceId(2)));
        let rising = curve(
            ValueUnit::Degrees,
            ValueMode::Hold,
            8,
            &[(0, 0.0), (4, 2.0)],
        );
        let falling = curve(
            ValueUnit::Degrees,
            ValueMode::Hold,
            4,
            &[(0, 0.0), (2, -1.0)],
        );
        let on_sheet = |number, start, what| {
            let item = Item::new(item_id(number), LANE, start, 3, what).unwrap();
            let at = SheetRef::Section(section);
            Arrange::AddItem { at, item }
        };
        let slower = ContextParam::Conductor {
            at: SettingsRef::Instance(second),
            param: ConductorParam::Tempo,
        };
        let edits: Vec<Edit> = vec![
            node(3, rising),
            node(4, falling),
            Edit::Song(song::Edit::Harmony(Some(n(3)))),
            Edit::Song(song::Edit::Feel(Some(0.2))),
            crate::fixture::section(1, 16),
            crate::fixture::instance(1, 1, 16),
            crate::fixture::instance(2, 1, 48),
            on_sheet(2, -2, What::Play(Play::of(n(2)))).into(),
            on_sheet(3, 6, What::Silence).into(),
            crate::fixture::in_instance(2, Setting::Harmony(Some(n(4)))),
            Edit::set(slower.into(), 90.0),
        ];
        round().edited(edits).unwrap()
    }

    #[test]
    fn a_window_over_a_song_sounds_what_the_song_does() {
        for project in [Project::sketch(), arranged()] {
            a_window_sounds_the_song(&project);
        }
        // The second is the harder song: its tempo changes, its odd steps are late,
        // and it is silent where a sheet says so.
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let project = arranged();
        let song = Walk::new(project.parts(), &grooves).song(&flags).unwrap();
        assert!(!song.tempo().is_steady());
        assert!(song.events_in(1).next().unwrap().start().steps() > 0.0);
        assert_eq!(song.events_in(22).len(), 0);
    }

    fn a_window_sounds_the_song(sketch: &Project) {
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let song = Walk::new(sketch.parts(), &grooves).song(&flags).unwrap();
        let live = Window {
            steps: song.steps(),
            ..window(0, playing(sketch, &flags), &grooves)
        };
        let live = live.compile().unwrap();
        // The same notes with the same locks, in whatever order each wrote them.
        for slot in 0..song.steps() {
            assert_eq!(heard_in(&live, slot), heard_in(&song, slot), "step {slot}");
        }
        assert_eq!(live.tempo(), song.tempo());
        assert_eq!(live.sound(), song.sound());
        assert_eq!(live.sounding(), song.sounding());
    }

    #[test]
    fn each_step_is_held_in_the_slot_its_number_falls_on() {
        let project = ending(&round(), EndRule::Loop);
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        // From transport step 254 the song plays its last two steps, then its first
        // six: steps 256 to 261 fall on slots 0 to 5, and steps 254 and 255 on 6 and 7.
        let live = window(254, playing(&project, &flags), &grooves);
        let heard = [60, 62, 64, 65, 60, 62, 64, 65].map(Some);
        assert_eq!(sounded(&live), heard);
        let score = live.compile().unwrap();
        let from = 254;
        assert_eq!(
            score.span(),
            Span::Live {
                from,
                stop_at: None
            }
        );
    }

    #[test]
    fn past_the_end_of_a_song_that_carries_on_nothing_written_plays() {
        let project = round();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let live = window(254, playing(&project, &flags), &grooves);
        let mut heard = [None; 8];
        heard[6..].copy_from_slice(&[Some(64), Some(65)]);
        assert_eq!(sounded(&live), heard);
    }

    #[test]
    fn a_launch_plays_in_the_place_of_its_lane_and_keeps_its_clock_past_the_end() {
        let project = round();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let over = |launched| {
            let now = Passage {
                launched,
                ..playing(&project, &flags)
            };
            sounded(&window(254, now, &grooves))
        };
        // The song's clock runs on: step 256 is the node's first again.
        let on_song = launched(Phase::Song, 0, 0);
        assert_eq!(over(&on_song), [60, 62, 64, 65, 60, 62, 64, 65].map(Some));
        // Two steps along it.
        let along = launched(Phase::Song, 2, 0);
        assert_eq!(over(&along), [64, 65, 60, 62, 64, 65, 60, 62].map(Some));
        // Its own clock counts from where it landed, and before that the lane is
        // silent: what is written for it does not play under a launch.
        let restarted = launched(Phase::Restart, 0, 256);
        let silent = [None, None];
        let heard = [60, 62, 64, 65, 60, 62].map(Some);
        assert_eq!(over(&restarted), [&heard[..], &silent[..]].concat()[..]);
    }

    #[test]
    fn a_launch_on_the_clock_of_a_section_counts_from_where_the_instance_begins() {
        let edits = [
            crate::fixture::section(1, 16),
            crate::fixture::instance(1, 1, 2),
        ];
        let project = round().edited(edits).unwrap();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let launched = launched(Phase::Section, 0, 0);
        let now = Passage {
            launched: &launched,
            ..playing(&project, &flags)
        };
        // Outside an instance the clock is the song's; the instance begins at step 2.
        let heard = [60, 62, 60, 62, 64, 65, 60, 62].map(Some);
        assert_eq!(sounded(&window(0, now, &grooves)), heard);
    }

    #[test]
    fn with_no_timeline_only_what_is_launched_plays_on_the_transport_clock() {
        let project = round();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let silent = Passage {
            timeline: None,
            ..playing(&project, &flags)
        };
        assert_eq!(sounded(&window(0, silent, &grooves)), [None; 8]);
        let launched = launched(Phase::Song, 0, 0);
        let now = Passage {
            launched: &launched,
            ..silent
        };
        let heard = [62, 64, 65, 60, 62, 64, 65, 60].map(Some);
        assert_eq!(
            sounded(&window(1, now, &grooves)),
            [&heard[7..], &heard[..7]].concat()[..]
        );
    }

    #[test]
    fn a_later_passage_is_heard_from_its_step_and_the_song_as_it_was_before() {
        let before = round();
        let cutoff = Address::Instrument {
            rack: RACK,
            param: InstrumentParam::Rack {
                param: RackParam::Cutoff,
            },
        };
        let other = Arrange::Item {
            item: item_id(1),
            edit: Change::What(What::Play(Play::of(n(2)))),
        };
        let after = before.edited([Edit::from(other)]).unwrap();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let (low, high) = ([(cutoff.into(), 0.25)], [(cutoff.into(), 0.75)]);
        let now = Passage {
            held: &low,
            ..playing(&before, &flags)
        };
        let then = Passage {
            held: &high,
            ..playing(&after, &flags)
        };
        let later = [(4, then)];
        let live = Window {
            later: &later,
            ..window(0, now, &grooves)
        };
        let heard = [60, 62, 64, 65, 67, 67, 67, 67].map(Some);
        assert_eq!(sounded(&live), heard);

        // The hand that moves at the boundary is one lane, read passage by passage.
        let score = live.compile().unwrap();
        let [lane] = score.sound().params() else {
            panic!("one lane, for the cutoff");
        };
        assert_eq!(lane.moving.values(), [[0.25; 4], [0.75; 4]].concat());
    }

    #[test]
    fn a_hand_on_a_strip_gain_is_heard_once_in_a_passage_its_modulation_is_not_in() {
        use cadence_model::modulation::{Edit as Modulate, Modulation};
        use cadence_playback::sound::MixerTarget;
        use cadence_sound::mixer::{MixerParam, StripParam, StripRef};
        let strip = StripRef::Rack(RACK);
        let gain = Address::Mixer(MixerParam::Strip {
            strip,
            param: StripParam::Gain,
        });
        // A modulation that leaves half of what the fader lets through, and then the
        // same song without it.
        let half = curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.5)]);
        let modulation = Modulation {
            id: id!(ModulationId(1)),
            name: name!("Duck"),
            target: gain.into(),
            node: n(3),
        };
        let edits = [node(3, half), Edit::Modulations(Modulate::Add(modulation))];
        let plain = round();
        let ducked = plain.edited(edits).unwrap();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let hand = [(gain.into(), 0.75)];
        let then = Passage {
            held: &hand,
            ..playing(&plain, &flags)
        };
        let later = [(4, then)];
        let live = Window {
            later: &later,
            ..window(0, playing(&ducked, &flags), &grooves)
        };
        let score = live.compile().unwrap();
        let sound = score.sound();
        // Where the modulation is, it scales the fader; where it is not, the hand
        // holds the fader and scales nothing.
        let scale = sound.moving(MixerTarget::GainScale(strip)).unwrap();
        assert_eq!(scale.values(), [[0.5; 4], [1.0; 4]].concat());
        let fader = sound.moving(MixerParam::Strip {
            strip,
            param: StripParam::Gain,
        });
        let written = plain.parts().written(gain).unwrap();
        let written = StripParam::Gain.spec().normalize(written);
        assert_eq!(fader.unwrap().values(), [[written; 4], [0.75; 4]].concat());
    }

    #[test]
    fn a_later_passage_moving_what_the_windows_mixer_lacks_moves_nothing() {
        use cadence_model::modulation::{Edit as Modulate, Modulation};
        use cadence_sound::mixer::{MixerParam, StripParam, StripRef};
        // The later song has a second rack, whose pan a modulation moves.
        let second = id!(RackId(2));
        let pan = Address::Mixer(MixerParam::Strip {
            strip: StripRef::Rack(second),
            param: StripParam::Pan,
        });
        let sway = curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.25)]);
        let modulation = Modulation {
            id: id!(ModulationId(1)),
            name: name!("Sway"),
            target: pan.into(),
            node: n(3),
        };
        let rack = Rack::empty(second, mixer::MixerName::new("Room").unwrap());
        let edits = [
            node(3, sway),
            Edit::Mixer(mixer::Edit::AddRack(rack)),
            Edit::Modulations(Modulate::Add(modulation)),
        ];
        let before = round();
        let after = before.edited(edits).unwrap();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let later = [(4, playing(&after, &flags))];
        let live = Window {
            later: &later,
            ..window(0, playing(&before, &flags), &grooves)
        };
        let score = live.compile().unwrap();
        assert!(score.sound().mixed().is_empty());
        let (_, later) = live.walks();
        assert_eq!(later[0].held_sound(), []);
    }

    #[test]
    fn a_lane_on_a_rack_the_window_has_no_instrument_for_sounds_nothing() {
        let before = round();
        let (rack, lane) = (id!(RackId(2)), id!(LaneId(2)));
        let item = Item::new(item_id(2), lane, 0, 256, What::Play(Play::of(n(2))));
        let edits: [Edit; 3] = [
            mixer::Edit::AddRack(Rack::playing(rack, name!("Bass"), Instrument::demo_bass()))
                .into(),
            Arrange::AddLane(Lane::new(lane, name!("Bass"), rack)).into(),
            Arrange::AddItem {
                at: SheetRef::Song,
                item: item.unwrap(),
            }
            .into(),
        ];
        let after = before.edited(edits).unwrap();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let later = [(4, playing(&after, &flags))];
        let live = Window {
            later: &later,
            ..window(0, playing(&before, &flags), &grooves)
        };
        // The new lane's rack is in the later song's mixer alone, and a window has
        // the first passage's: the lane waits until its rack is heard.
        assert_eq!(sounded(&live), [60, 62, 64, 65, 60, 62, 64, 65].map(Some));
        let heard = window(0, playing(&after, &flags), &grooves)
            .compile()
            .unwrap();
        assert_eq!(heard.events_in(0).len(), 2);
    }

    #[test]
    fn an_audition_takes_its_rack_and_alone_it_is_all_that_is_heard() {
        let project = ending(&round(), EndRule::Stop);
        let mut flags = LiveFlags::default();
        flags.muted_racks.insert(RACK);
        let grooves = GrooveBank::empty();
        let audition = |alone| Audition {
            node: n(2),
            rack: RACK,
            since: 4,
            length: NonZeroU32::MIN,
            alone,
        };
        let live = |alone| Window {
            audition: Some(audition(alone)),
            ..window(0, playing(&project, &flags), &grooves)
        };
        let with = live(false);
        assert_eq!(sounded(&with), [60, 62, 64, 65, 67, 67, 67, 67].map(Some));
        let score = with.compile().unwrap();
        assert_eq!(score.events_in(4).next().unwrap().lane(), None);
        assert!(score.sound().flags().muted_racks.contains(&RACK));

        // A note auditioned starts where it is in its step.
        let late = node(3, notes(1, &[(0, at(degree(5), 0.25))]));
        let project = project.edited([late]).unwrap();
        let later = Window {
            audition: Some(Audition {
                node: n(3),
                ..audition(true)
            }),
            ..window(0, playing(&project, &flags), &grooves)
        };
        let score = later.compile().unwrap();
        let start = score.events_in(4).next().map(|event| event.start().steps());
        assert_eq!(start, Some(0.25));

        let alone = live(true);
        let heard = [
            None,
            None,
            None,
            None,
            Some(67),
            Some(67),
            Some(67),
            Some(67),
        ];
        assert_eq!(sounded(&alone), heard);
        let score = alone.compile().unwrap();
        assert!(score.sound().flags().muted_racks.is_empty());
    }

    #[test]
    fn a_launch_or_an_audition_of_what_is_not_notes_is_refused_alike() {
        use cadence_model::material::nodes::Mistyped;
        let rhythm = node(3, crate::fixture::rhythm("x..."));
        let project = round().edited([rhythm]).unwrap();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let song = project.parts();
        let missing = Unread::Mistyped(Mistyped::Missing(n(9)));
        assert_eq!(playable(song, n(2)), Ok(()));
        assert_eq!(playable(song, n(3)), Err(Unread::Kind(n(3))));
        assert_eq!(playable(song, n(9)), Err(missing));
        let launching = |node, since| {
            let launch = Launch::of(n(node));
            [Launched {
                lane: LANE,
                launch,
                since,
            }]
        };
        let auditioning = |node, since| Audition {
            node: n(node),
            rack: RACK,
            since,
            length: NonZeroU32::MIN,
            alone: false,
        };
        let refused = |by, step, why| Err(Uncompiled::Unplayed(Unplayed { by, step, why }));
        // Whether or not it begins to play within the window, it is refused at the
        // window's first step.
        for since in [2, 100] {
            for (node, why) in [(3, Unread::Kind(n(3))), (9, missing)] {
                let launched = launching(node, since);
                let now = Passage {
                    launched: &launched,
                    ..playing(&project, &flags)
                };
                let launch = window(0, now, &grooves);
                let by = Player::Lane(LANE);
                assert_eq!(launch.compile(), refused(by, 0, why));
                let audition = Window {
                    audition: Some(auditioning(node, since)),
                    ..window(0, playing(&project, &flags), &grooves)
                };
                let by = Player::Audition(RACK);
                assert_eq!(audition.compile(), refused(by, 0, why));
            }
        }
        // What cannot be played in a later passage is refused as well.
        let launched = launching(3, 2);
        let then = Passage {
            launched: &launched,
            ..playing(&project, &flags)
        };
        let later = [(4, then)];
        let live = Window {
            later: &later,
            ..window(0, playing(&project, &flags), &grooves)
        };
        let why = Unread::Kind(n(3));
        assert_eq!(live.compile(), refused(Player::Lane(LANE), 4, why));
    }

    #[test]
    fn a_launch_or_an_audition_of_notes_that_cannot_be_read_is_refused_alike() {
        // Each stack plays the one before it twice: the thirteenth strikes 512 notes.
        let mut edits = vec![node(4, notes(1, &[(0, degree(1))]))];
        for number in 5..=13 {
            edits.push(node(
                number,
                stage(Transform::Stack, number - 1, &[number - 1]),
            ));
        }
        let project = round().edited(edits).unwrap();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let launched = [Launched {
            lane: LANE,
            launch: Launch::of(n(13)),
            since: 2,
        }];
        let launch = Window {
            now: Passage {
                launched: &launched,
                ..playing(&project, &flags)
            },
            ..window(0, playing(&project, &flags), &grooves)
        };
        let audition = Window {
            audition: Some(Audition {
                node: n(13),
                rack: RACK,
                since: 2,
                length: NonZeroU32::MIN,
                alone: false,
            }),
            ..window(0, playing(&project, &flags), &grooves)
        };
        // Each where it begins to play.
        let crowded = |by| {
            let why = Unread::Crowded(n(13));
            Err(Uncompiled::Unplayed(Unplayed { by, step: 2, why }))
        };
        assert_eq!(launch.compile(), crowded(Player::Lane(LANE)));
        assert_eq!(audition.compile(), crowded(Player::Audition(RACK)));
    }

    #[test]
    fn a_note_the_feel_plays_past_its_step_comes_from_the_step_and_the_item_that_strike_it() {
        let late = (1, notes(2, &[(1, at(degree(1), 0.8))]));
        let other = (2, notes(1, &[(0, degree(3))]));
        let edits = [
            item(1, Play::of(n(1)), 0, 2),
            item(2, Play::of(n(2)), 2, 2),
            Edit::set(Address::Song(ConductorParam::Feel), 0.4),
        ];
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        // The step each note is written on, where it starts in hundredths of a step
        // from there, and which it is, over the second and third steps.
        let from_the_second_step = |project: &Project| {
            let live = window(0, playing(project, &flags), &grooves);
            let score = live.compile().expect("the window compiles");
            let struck = (1..3).flat_map(|slot| {
                score.events_in(slot).map(move |event| {
                    let start = (event.start().steps() * 100.0).round() as i32;
                    (slot, start, event.tones().lead().pitch.get())
                })
            });
            struck.collect::<Vec<_>>()
        };
        // Written on the second step and played into the third, a note stays with the
        // second and with the item that strikes it, whatever the third plays.
        let project = band([late.clone(), other]).edited(edits).unwrap();
        assert_eq!(from_the_second_step(&project), [(1, 120, 60), (2, 0, 64)]);
        let feel = Edit::set(Address::Song(ConductorParam::Feel), 0.4);
        let alone = band([late])
            .edited([item(1, Play::of(n(1)), 0, 2), feel])
            .unwrap();
        assert_eq!(from_the_second_step(&alone), [(1, 120, 60)]);
    }

    #[test]
    fn an_item_and_a_launch_keep_what_the_feel_plays_past_a_songs_last_step_on_that_step() {
        let late = (1, notes(2, &[(1, at(degree(1), 0.8))]));
        let feel = Edit::set(Address::Song(ConductorParam::Feel), 0.4);
        let bare = band([late]).edited([feel]).unwrap();
        let steps = bare.parts().steps();
        let looping = |project: &Project| ending(project, EndRule::Loop);
        let written = looping(&bare)
            .edited([item(1, Play::of(n(1)), 0, steps as u32)])
            .unwrap();
        let bare = looping(&bare);
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let launched = launched(Phase::Song, 0, 0);
        let launch = Passage {
            launched: &launched,
            ..playing(&bare, &flags)
        };
        // Over the last two steps of the song and the first two as it comes round.
        let from = steps - 2;
        for now in [playing(&written, &flags), launch] {
            let score = window(from, now, &grooves).compile().unwrap();
            let starts: Vec<Vec<i32>> = (from..from + 4)
                .map(|step| {
                    let events = score.events_at(step);
                    let starts = events.map(|event| (event.start().steps() * 100.0).round());
                    starts.map(|start| start as i32).collect()
                })
                .collect();
            assert_eq!(starts, [vec![], vec![120], vec![], vec![120]]);
        }
    }

    #[test]
    fn a_region_played_round_keeps_each_note_the_feel_plays_past_a_step_on_the_step_that_struck_it()
    {
        let late = notes(4, &[(1, at(degree(1), 0.8)), (3, at(degree(5), 0.8))]);
        let project = band([(1, late)])
            .edited([
                item(1, Play::of(n(1)), 0, 8),
                Edit::set(Address::Song(ConductorParam::Feel), 0.4),
            ])
            .unwrap();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let round = cadence_playback::timeline::Region::new(2, 2);
        let passage = Passage {
            timeline: Some(Segment::new(0, 0, round, EndRule::Loop)),
            ..playing(&project, &flags)
        };
        let score = window(0, passage, &grooves).compile().unwrap();
        // The song plays steps 0, 1, 2, 3, 2, 3, 2, 3: what each struck, and when it
        // starts past the start of the step.
        let struck: Vec<Vec<(i32, u8)>> = (0..8)
            .map(|slot| {
                let events = score.events_in(slot).map(|event| {
                    let start = (event.start().steps() * 100.0).round() as i32;
                    (start, event.tones().lead().pitch.get())
                });
                events.collect()
            })
            .collect();
        let fifth = vec![(120, 67)];
        let nothing = Vec::new();
        assert_eq!(
            struck,
            [
                nothing.clone(),
                vec![(120, 60)],
                nothing.clone(),
                fifth.clone(),
                nothing.clone(),
                fifth.clone(),
                nothing,
                fifth,
            ]
        );
    }

    #[test]
    fn playback_stops_where_a_song_that_stops_runs_out_while_it_is_the_one_heard() {
        let stopping = ending(&round(), EndRule::Stop);
        let looping = ending(&round(), EndRule::Loop);
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let stop_at_from = |from, later: &[(u64, Passage<'_>)]| {
            let live = Window {
                later,
                ..window(from, playing(&stopping, &flags), &grooves)
            };
            match live.compile().unwrap().span() {
                Span::Live { stop_at, .. } => stop_at,
                Span::Song { .. } => panic!("a window is live"),
            }
        };
        let stop_at = |later: &[(u64, Passage<'_>)]| stop_at_from(252, later);
        assert_eq!(stop_at(&[]), Some(256));
        // A song that loops takes over before the end, where it is, or only after it.
        assert_eq!(stop_at(&[(255, playing(&looping, &flags))]), None);
        assert_eq!(stop_at(&[(256, playing(&looping, &flags))]), None);
        assert_eq!(stop_at(&[(257, playing(&looping, &flags))]), Some(256));
        // A window that ends where the song does stops there.
        assert_eq!(stop_at_from(248, &[]), Some(256));
        // Before the window reaches it, the end is out of sight.
        let early = window(0, playing(&stopping, &flags), &grooves);
        let from = 0;
        let span = Span::Live {
            from,
            stop_at: None,
        };
        assert_eq!(early.compile().unwrap().span(), span);
    }

    #[test]
    fn past_the_end_the_tempo_stays_as_it_was_at_the_last_step() {
        let section = id!(SectionId(1));
        let tempo = ContextParam::Conductor {
            at: SettingsRef::Section(section),
            param: ConductorParam::Tempo,
        };
        let edits = [
            Edit::set(Address::Song(ConductorParam::Tempo), 120.0),
            crate::fixture::section(1, 2),
            crate::fixture::instance(1, 1, 254),
            Edit::set(tempo.into(), 90.0),
        ];
        let project = round().edited(edits).unwrap();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let score = window(252, playing(&project, &flags), &grooves)
            .compile()
            .unwrap();
        let at = |step: usize| score.tempo().at(step % 8).as_f64();
        assert_eq!(
            [at(253), at(254), at(255), at(256), at(259)],
            [120.0, 90.0, 90.0, 90.0, 90.0]
        );
    }

    #[test]
    fn a_launch_takes_its_own_lane_alone_and_its_notes_hold_the_controls_of_the_rack() {
        // A second lane on the same rack, and a node the song lays nowhere: a note
        // through a stage that holds the rack's cutoff.
        let second = id!(LaneId(2));
        let level = curve(ValueUnit::Normalized, ValueMode::Hold, 1, &[(0, 0.25)]);
        let held = Transform::Control {
            target: ControlName::new("cutoff").unwrap(),
        };
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, notes(1, &[(0, degree(5))])),
            (3, level),
            (4, stage(held, 2, &[3])),
        ];
        let edits: [Edit; 2] = [
            item(1, Play::of(n(1)), 0, 256),
            Arrange::AddLane(Lane::new(second, name!("Second"), RACK)).into(),
        ];
        let project = band(nodes).edited(edits).unwrap();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let launched = [Launched {
            lane: second,
            launch: Launch::of(n(4)),
            since: 2,
        }];
        let live = Window {
            from: 0,
            steps: 4,
            now: Passage {
                song: project.parts(),
                flags: &flags,
                launched: &launched,
                timeline: Some(Segment::new(0, 0, None, EndRule::Loop)),
                held: &[],
            },
            later: &[],
            audition: None,
            grooves: &grooves,
        };
        let score = live.compile().unwrap();
        let lanes = |slot| {
            let events = score.events_in(slot);
            events.map(|event| event.lane()).collect::<Vec<_>>()
        };
        assert_eq!(lanes(1), [Some(LANE)]);
        assert_eq!(lanes(2), [Some(LANE), Some(second)]);
        let launched = score.events_in(2).nth(1).unwrap();
        let [lock] = launched.locks() else {
            panic!("the stage holds one control");
        };
        let lead = project.parts().mixer.instrument(RACK).unwrap();
        let cutoff = lead.note_control("cutoff").unwrap();
        assert_eq!((lock.control(), lock.position()), (cutoff, 0.25));
    }

    #[test]
    fn a_launched_node_follows_the_songs_harmony_and_feel_as_an_item_does() {
        // The first degree on every step, in a song whose harmony is two degrees up
        // over its second bar and whose every second step is late.
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, degrees(32, &[(0, 0.0), (16, 2.0)])),
        ];
        let conducted = [
            Edit::Song(song::Edit::Harmony(Some(n(2)))),
            Edit::Song(song::Edit::Feel(Some(0.2))),
        ];
        // Nothing is written for the lane of the song the node is launched over.
        let bare = band(nodes).edited(conducted).unwrap();
        let written = bare.edited([item(1, Play::of(n(1)), 0, 32)]).unwrap();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let song = Walk::new(written.parts(), &grooves).song(&flags).unwrap();
        let launched = launched(Phase::Song, 0, 0);
        let now = Passage {
            launched: &launched,
            ..playing(&bare, &flags)
        };
        let live = Window {
            steps: 32,
            ..window(0, now, &grooves)
        };
        let live = live.compile().unwrap();
        let sounded = |score: &Score, slot| {
            let events = score.events_in(slot);
            let sounded = events.map(|event| (event.start(), *event.tones()));
            sounded.collect::<Vec<_>>()
        };
        for slot in 0..32 {
            assert_eq!(sounded(&live, slot), sounded(&song, slot), "step {slot}");
        }
        // When each of four steps is struck, in hundredths of the step, and the note.
        let heard = [0, 1, 16, 17].map(|slot| {
            let [(start, tones)] = sounded(&live, slot)[..] else {
                panic!("one note at step {slot}");
            };
            let hundredths = (start.steps() * 100.0).round() as i32;
            (hundredths, tones.lead().pitch.get())
        });
        assert_eq!(heard, [(0, 60), (20, 60), (0, 64), (20, 64)]);
    }

    #[test]
    fn two_lanes_that_play_one_node_each_carry_what_their_own_item_read() {
        // The last note of each round is struck so late that a swing carries it over
        // into the first step of the next.
        let nodes = [
            (1, notes(16, &[(15, at(degree(1), 0.8))])),
            (2, stage(Transform::Swing { amount: 0.35 }, 1, &[])),
        ];
        let second = id!(LaneId(2));
        let on = |lane, number, start: u32, length| -> Edit {
            let play = What::Play(Play::of(n(2)));
            let item = Item::new(item_id(number), lane, start as i32, length, play);
            let (at, item) = (SheetRef::Song, item.unwrap());
            Arrange::AddItem { at, item }.into()
        };
        // One lane plays the node from the song's first step and has a note to carry
        // into step 16; the other begins at step 16, with nothing read before it.
        for (early, late) in [(LANE, second), (second, LANE)] {
            let lanes = [
                Arrange::AddLane(Lane::new(second, name!("Second"), RACK)).into(),
                on(early, 1, 0, 32),
                on(late, 2, 16, 16),
            ];
            let two = band(nodes.clone()).edited(lanes).unwrap();
            let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
            let song = Walk::new(two.parts(), &grooves).song(&flags).unwrap();
            let live = Window {
                steps: 32,
                ..window(0, playing(&two, &flags), &grooves)
            };
            let live = live.compile().unwrap();
            assert_eq!(song.events_in(16).len(), 1, "carried by {early:?} alone");
            for slot in 0..32 {
                assert_eq!(heard_in(&live, slot), heard_in(&song, slot), "step {slot}");
            }
        }
    }

    #[test]
    fn a_window_read_remembering_little_is_the_window_read_remembering_much() {
        let project = crate::song::tests::recalling();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let launched = [Launched {
            lane: LANE,
            launch: Launch::of(n(7)),
            since: 40,
        }];
        let launching = Passage {
            launched: &launched,
            ..playing(&project, &flags)
        };
        let auditioned = Audition {
            node: n(7),
            rack: RACK,
            since: 100,
            length: NonZeroU32::new(64).unwrap(),
            alone: false,
        };
        let windows = [
            Window {
                steps: 256,
                ..window(0, playing(&project, &flags), &grooves)
            },
            Window {
                steps: 256,
                ..window(0, launching, &grooves)
            },
            Window {
                steps: 256,
                audition: Some(auditioned),
                ..window(0, playing(&project, &flags), &grooves)
            },
        ];
        for live in windows {
            let score = live.compile().unwrap();
            assert!(score.events_in(200).count() > 0);
            for most in [1, 200] {
                assert_eq!(live.compiled(most), Ok(score.clone()), "{most}");
            }
        }
    }

    /// A band whose lane plays a degree on every step of the song.
    fn every_step(degree: i16) -> Project {
        let nodes = [(1, notes(1, &[(0, self::degree(degree))]))];
        band(nodes)
            .edited([item(1, Play::of(n(1)), 0, 32)])
            .unwrap()
    }

    #[test]
    fn a_window_is_heard_as_the_passages_heard_in_it() {
        let songs = [every_step(1), every_step(2), every_step(3), every_step(4)];
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let [first, second, third, fourth] = songs.each_ref().map(|song| playing(song, &flags));
        // Three passages begin at the second of two steps, and one where the window
        // ends: the last of the three is heard there.
        let later = [(1, second), (1, third), (1, fourth), (2, second)];
        let live = Window {
            steps: 2,
            later: &later,
            ..window(0, first, &grooves)
        };
        let heard = Window {
            later: &later[2..3],
            ..live
        };
        let score = live.compile().unwrap();
        assert_eq!(Ok(score.clone()), heard.compile());
        assert_eq!(live.resounded(&score), heard.resounded(&score));
        let pitch = |slot| heard_in(&score, slot)[0].3.lead().pitch.get();
        assert_eq!([pitch(0), pitch(1)], [60, 65]);
        // Passages that begin together, in a run, begin one window, which is heard as
        // the last of them; one never heard begins no window, though its mixer differs.
        let room = Rack::empty(id!(RackId(2)), mixer::MixerName::new("Room").unwrap());
        let elsewhere = songs[1].edited([Edit::Mixer(mixer::Edit::AddRack(room))]);
        let elsewhere = elsewhere.unwrap();
        let unheard = playing(&elsewhere, &flags);
        let later = [(1, unheard), (1, third), (1, fourth)];
        let run = Run {
            from: 0,
            steps: 2,
            now: first,
            later: &later,
            grooves: &grooves,
        };
        let windows = run.windows(NonZeroUsize::new(16).unwrap());
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].compile(), heard.compile());
        // A later passage begins after the first step, and with the one before it if it
        // is given as beginning sooner.
        let at_once: &[(u64, Passage<'_>)] = &[(0, second), (2, fourth)];
        let sooner: &[(u64, Passage<'_>)] = &[(2, second), (1, fourth)];
        let after_the_first: &[(u64, Passage<'_>)] = &[(1, second), (2, fourth)];
        let together: &[(u64, Passage<'_>)] = &[(2, fourth)];
        for (given, heard) in [(at_once, after_the_first), (sooner, together)] {
            let window = |later| Window {
                steps: 3,
                later,
                ..live
            };
            assert_eq!(window(given).compile(), window(heard).compile());
            let run = Run {
                steps: 3,
                later: given,
                ..run
            };
            let windows = run.windows(NonZeroUsize::new(16).unwrap());
            assert_eq!(windows.len(), 1);
            assert_eq!(windows[0].compile(), window(heard).compile());
        }
        // One that begins where a window is full begins the next.
        let later = [(2, fourth)];
        let run = Run {
            steps: 4,
            later: &later,
            ..run
        };
        let windows = run.windows(NonZeroUsize::new(2).unwrap());
        let pitches = windows.iter().flat_map(|window| {
            let score = window.compile().unwrap();
            (0..2).map(move |slot| heard_in(&score, slot)[0].3.lead().pitch.get())
        });
        assert_eq!(pitches.collect::<Vec<_>>(), [60, 60, 65, 65]);
    }

    #[test]
    fn the_passages_of_a_window_each_hear_their_own_song_at_one_song_step() {
        // Two songs, each from its first step: one at each step of the window.
        let songs = [every_step(1), every_step(2)];
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let end = songs[1].parts().song.end;
        let again = Passage {
            timeline: Some(Segment::new(1, 0, None, end)),
            ..playing(&songs[1], &flags)
        };
        let later = [(1, again)];
        let live = Window {
            steps: 2,
            later: &later,
            ..window(0, playing(&songs[0], &flags), &grooves)
        };
        let score = live.compile().unwrap();
        let pitch = |slot| heard_in(&score, slot)[0].3.lead().pitch.get();
        assert_eq!([pitch(0), pitch(1)], [60, 62]);
    }

    #[test]
    fn the_passages_of_a_window_remember_no_more_than_one_walk_does_in_all() {
        // A reading near the limit at each of two bars' steps, of a node with nothing
        // in it four stretches deep, and a passage beginning at each step.
        let faster = |num| Transform::TimeScale { num, den: 1 };
        let nodes = [
            (1, notes(1024, &[])),
            (2, stage(faster(13), 1, &[])),
            (3, stage(Transform::Transpose { semitones: 1 }, 2, &[])),
            (4, stage(faster(16), 3, &[])),
            (5, stage(faster(16), 4, &[])),
            (6, stage(faster(16), 5, &[])),
        ];
        let bars = Edit::Song(song::Edit::Bars(
            cadence_music::tempo::BarCount::new(2).unwrap(),
        ));
        let project = band(nodes)
            .edited([bars, item(1, Play::of(n(6)), 0, 32)])
            .unwrap();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let passage = playing(&project, &flags);
        let later: Vec<(u64, Passage<'_>)> = (1..32).map(|at| (at, passage)).collect();
        let live = Window {
            steps: 32,
            later: &later,
            ..window(0, passage, &grooves)
        };
        for most in [MOST_HELD / 4, MOST_HELD] {
            let (mut first, mut later) = live.walks();
            let mut readers = Readers::sharing(&mut first, &mut later, most);
            assert!(live.compiled_by(&mut readers).is_ok());
            // The passages fill what they may, and all of them hold no more than one
            // walk may.
            let walks = std::iter::once(&first).chain(&later);
            let peak: usize = walks.map(|walk| walk.memory.peak()).sum();
            assert!(
                (most - most / 64..=most).contains(&peak),
                "{peak} of {most}"
            );
        }
    }

    #[test]
    fn a_step_with_too_many_notes_played_late_is_refused_at_the_step_of_the_song_or_the_transport()
    {
        use cadence_model::material::node::Body;
        use cadence_playback::score::{Untaken, MOST_LATE};
        // Five lanes each playing on every step a fifth of the most notes a step may
        // start late, and one more for one of them.
        let late = |count: usize| {
            let written: Vec<(u32, cadence_music::note::Note)> =
                (0..count).map(|_| (0, at(degree(1), 0.5))).collect();
            notes(1, &written)
        };
        let share = MOST_LATE / 5;
        let nodes: [(u64, Body); 2] = [(1, late(share)), (2, late(MOST_LATE - 4 * share + 1))];
        let mut edits = vec![item(1, Play::of(n(2)), 0, 256)];
        let names = [name!("Two"), name!("Three"), name!("Four"), name!("Five")];
        for (number, name) in (2..).zip(names) {
            let lane = cadence_id::LaneId::new(number).unwrap();
            let item = Item::new(item_id(number), lane, 0, 256, What::Play(Play::of(n(1))));
            edits.push(Arrange::AddLane(Lane::new(lane, name, RACK)).into());
            edits.push(
                Arrange::AddItem {
                    at: SheetRef::Song,
                    item: item.unwrap(),
                }
                .into(),
            );
        }
        let project = band(nodes).edited(edits).unwrap();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let song = Walk::new(project.parts(), &grooves).song(&flags);
        let crowded = |step| Uncompiled::Untaken {
            step,
            why: Untaken::TooManyLate,
        };
        assert_eq!(song, Err(crowded(0)));
        // A window from the fifth transport step holds it in its second slot.
        let live = Window {
            steps: 4,
            ..window(5, playing(&project, &flags), &grooves)
        };
        assert_eq!(live.slot(5), 1);
        assert_eq!(live.compile(), Err(crowded(5)));
    }
}

#[cfg(test)]
mod changes {
    use super::*;
    use crate::fixture::{band, degree, item, n, notes, rhythm, LANE, RACK};
    use cadence_id::id;
    use cadence_model::address::Address;
    use cadence_model::arrangement::context::ConductorParam;
    use cadence_model::arrangement::item::Play;
    use cadence_model::material::node;
    use cadence_model::material::nodes;
    use cadence_model::material::transform::Transform;
    use cadence_model::project::{Edit, Project};
    use cadence_music::time::EndRule;
    use cadence_notation::name;
    use cadence_sound::mixer::{self, EffectDevice, EffectKind, FilterEffect};
    use cadence_sound::mixer::{MixerParam, StripParam, StripRef};
    use std::num::NonZeroUsize;

    const MASTER_GAIN: MixerParam = MixerParam::Strip {
        strip: StripRef::Master,
        param: StripParam::Gain,
    };

    /// A band that plays a note on every step, whose master has a filter that follows
    /// a rhythm.
    fn filtered() -> Project {
        let follows = FilterEffect {
            env_node_id: Some(n(2)),
            ..FilterEffect::default()
        };
        let filter = EffectDevice::new(
            id!(EffectId(1)),
            name!("Gate"),
            false,
            EffectKind::Filter(follows),
        );
        let edits: [Edit; 2] = [
            item(1, Play::of(n(1)), 0, 256),
            mixer::Edit::AddEffect {
                strip: StripRef::Master,
                effect: filter.unwrap(),
                slot: None,
            }
            .into(),
        ];
        let nodes = [(1, notes(1, &[(0, degree(1))])), (2, rhythm("x---"))];
        band(nodes).edited(edits).unwrap()
    }

    fn redefined(
        project: &Project,
        number: u64,
        body: cadence_model::material::node::Body,
    ) -> Project {
        let edit = nodes::Edit::Node {
            node: n(number),
            edit: node::Edit::Redefine(body),
        };
        project.edited([Edit::from(edit)]).unwrap()
    }

    /// Sixteen steps of a song that goes round, from transport step 8.
    fn window<'a>(
        project: &'a Project,
        flags: &'a LiveFlags,
        grooves: &'a GrooveBank,
    ) -> Window<'a> {
        Window {
            from: 8,
            steps: 16,
            now: Passage {
                song: project.parts(),
                flags,
                launched: &[],
                timeline: Some(Segment::new(0, 0, None, EndRule::Loop)),
                held: &[],
            },
            later: &[],
            audition: None,
            grooves,
        }
    }

    #[test]
    fn a_filter_that_follows_what_cannot_be_read_refuses_the_window_and_the_song() {
        // Each stack plays the one before it twice: the twelfth strikes 512 times.
        let mut edits = vec![crate::fixture::node(3, rhythm("x..."))];
        for number in 4..=12 {
            let stack = crate::fixture::stage(Transform::Stack, number - 1, &[number - 1]);
            edits.push(crate::fixture::node(number, stack));
        }
        let project = filtered().edited(edits).unwrap();
        let project = redefined(
            &project,
            2,
            crate::fixture::stage(Transform::Stack, 12, &[]),
        );
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let refused = Err(Uncompiled::Unread(Unread::Crowded(n(12))));
        assert_eq!(window(&project, &flags, &grooves).compile(), refused);
        let mut walk = Walk::new(project.parts(), &grooves);
        assert_eq!(walk.song(&flags), refused);
    }

    #[test]
    fn a_change_waits_unless_it_is_to_the_mixer_or_to_what_a_filter_follows() {
        let now = filtered();
        let grooves = GrooveBank::empty();
        let waits = |next: &Project| waits(now.parts(), next.parts(), &grooves);
        assert!(waits(&now));
        assert!(waits(&redefined(&now, 1, notes(1, &[(0, degree(3))]))));
        let slower = Edit::set(Address::Song(ConductorParam::Tempo), 90.0);
        assert!(waits(&now.edited([slower]).unwrap()));
        let quieter = Edit::set(Address::Mixer(MASTER_GAIN), 0.25);
        assert!(!waits(&now.edited([quieter]).unwrap()));
        assert!(!waits(&redefined(&now, 2, rhythm("x-x-"))));
    }

    #[test]
    fn a_run_is_cut_into_windows_where_one_is_full_and_where_the_mixer_or_its_racks_change() {
        let first = filtered();
        let rewritten = redefined(&first, 1, notes(1, &[(0, degree(3))]));
        let quieter = Edit::set(Address::Mixer(MASTER_GAIN), 0.25);
        let quieter = rewritten.edited([quieter]).unwrap();
        let grooves = GrooveBank::empty();
        let heard = LiveFlags::default();
        let lane_muted = LiveFlags {
            muted_lanes: [LANE].into(),
            ..LiveFlags::default()
        };
        let rack_muted = LiveFlags {
            muted_racks: [RACK].into(),
            ..LiveFlags::default()
        };
        let passage = |project, flags| window(project, flags, &grooves).now;
        // The song as it was; its notes rewritten at step 10; a lane muted at 20; the
        // master turned down at 30; a rack muted at 40; and the song again at 40.
        let later = [
            (10, passage(&rewritten, &heard)),
            (20, passage(&rewritten, &lane_muted)),
            (30, passage(&quieter, &lane_muted)),
            (40, passage(&quieter, &heard)),
            (40, passage(&quieter, &rack_muted)),
        ];
        let run = Run {
            from: 4,
            steps: 60,
            now: passage(&first, &heard),
            later: &later,
            grooves: &grooves,
        };
        let cut = |most: usize| {
            let windows = run.windows(NonZeroUsize::new(most).unwrap());
            let cut = windows.iter().map(|window| {
                let later: Vec<u64> = window.later.iter().map(|(at, _)| *at).collect();
                (window.from, window.steps, later)
            });
            cut.collect::<Vec<_>>()
        };
        // New notes and a muted lane are later passages of one window. Another mixer
        // and another rack muted each begin a window of their own.
        assert_eq!(
            cut(1024),
            [(4, 26, vec![10, 20]), (30, 10, vec![]), (40, 24, vec![])]
        );
        // A full window ends where it is full, and the next begins with what was last
        // heard in it.
        assert_eq!(
            cut(12),
            [
                (4, 12, vec![10]),
                (16, 12, vec![20]),
                (28, 2, vec![]),
                (30, 10, vec![]),
                (40, 12, vec![]),
                (52, 12, vec![])
            ]
        );
        let windows = run.windows(NonZeroUsize::new(12).unwrap());
        assert!(std::ptr::eq(
            windows[1].now.song.nodes,
            rewritten.parts().nodes
        ));
        assert!(std::ptr::eq(windows[4].now.flags, &rack_muted));
        // Every window of a run compiles, and the windows cover it end to end.
        for window in &windows {
            window.compile().unwrap();
        }
        let covered: usize = windows.iter().map(|window| window.steps).sum();
        assert_eq!(covered, 60);
    }

    #[test]
    fn a_score_takes_the_sound_and_the_tempo_as_they_are_now_and_keeps_its_notes() {
        let before = filtered();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let edits = [
            Edit::set(Address::Mixer(MASTER_GAIN), 0.25),
            Edit::set(Address::Song(ConductorParam::Tempo), 90.0),
        ];
        let after = before.edited(edits).unwrap();
        let song = Walk::new(before.parts(), &grooves).song(&flags).unwrap();
        let mut walk = Walk::new(after.parts(), &grooves);
        let resounded = walk.resounded(&song, &flags).unwrap();
        assert_eq!(resounded, walk.song(&flags).unwrap());

        let live = window(&before, &flags, &grooves).compile().unwrap();
        let resounded = window(&after, &flags, &grooves).resounded(&live).unwrap();
        assert_eq!(
            resounded,
            window(&after, &flags, &grooves).compile().unwrap()
        );

        // A score is given the sound of the stretch it covers and no other.
        assert_eq!(walk.resounded(&live, &flags), Err(Uncompiled::Elsewhere));
        assert_eq!(
            window(&after, &flags, &grooves).resounded(&song),
            Err(Uncompiled::Elsewhere)
        );
        let elsewhere = Window {
            from: 24,
            ..window(&after, &flags, &grooves)
        };
        assert_eq!(elsewhere.resounded(&live), Err(Uncompiled::Elsewhere));
    }
}
