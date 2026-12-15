//! The one walk of the graph.
//!
//! Whatever a node yields — a curve, hits or notes — it is read by `Walk::read`: the
//! node that stands in for it is found, a stage switched off is passed through, and a
//! stage that only changes when its input is read sends the reading on at another time.
//! What differs from one yield to the next is on `Yield`: what a written node gives,
//! what a stretch and a reversal mean for it, and the stages only it has.
//!
//! What a reading costs is counted as it is done, as if nothing were remembered.
//! Reading a step of a node costs one, and one more for each note or hit it yields,
//! besides what each reading it makes costs: of a step of an input, of a curve that
//! moves a setting, or of the harmony. A curve read at a point costs one for each node
//! on its path, and an arpeggio one for each tone its step holds at each of its ticks.
//! A reading that would cost more than [`MOST_WORK`] is refused, naming the node it was
//! reading when its count passed. What is remembered keeps what it cost beside it, and
//! recalling it costs that again; it is not recalled where that would not fit, nor
//! where reading it again would go deeper than a reading may. So whether a reading is
//! made, and where it is refused, are the project's and the step's alone, whatever was
//! read before it.
//!
//! The count bounds what a reading does, each unit of it a step, a note, a hit, a tone
//! looked at, or a reading remembered or recalled, but for one thing beside it: each
//! seat a reading is made in, and each value read at a song step, asks the model which
//! of the song's instances its song step lies in, which the model finds by searching
//! them. The walk keeps the answer for the song step asked for last, so that the song's
//! seats, a launch's and the values read at a song step ask once for each song step a
//! reading moves to; an item's seat asks the model where the item is played
//! (`Parts::scope_of`) each time one is made. What is worked out once for each node and
//! instance a walk meets, what a node resolves to, what it takes from the song and how
//! a curve of it moves, is bounded by the graph and done once for the walk.
//!
//! What a reading holds while it is made is bounded the same way, since every note it
//! handles is paid for. The most of it is an arpeggio's list of the tones still held,
//! gathered from every step it reads back, as far as the longest gate lasts. What is
//! remembered between readings is held to a stated amount, of 64 MiB at most, and the
//! song steps it began with are forgotten first.

use crate::clock;
use crate::memory::{Kept, Memory};
use crate::trail::{Seen, Trail};
use cadence_id::{InstanceId, ItemId, NodeId, RackId};
use cadence_model::address::Target;
use cadence_model::arrangement::laid::{Laid, Lay};
use cadence_model::material::node::Body;
use cadence_model::material::nodes::{Mistyped, Resolved, MAX_CHAIN, MAX_DEPTH};
use cadence_model::material::transform::{NodeParam, Transform};
use cadence_model::project::Parts;
use cadence_model::scope::Scope;
use cadence_music::curve::ValueMode;
use cadence_sound::control::Control;
use cadence_sound::filter_grooves::GrooveBank;
use std::collections::HashMap;

/// The most a node may strike in one step, notes or hits. It is far past any chord
/// or roll heard as one, and it keeps a step of stacks upon stacks from growing
/// without end.
pub const MOST_STRUCK: usize = 256;

/// Refuses what lies `depth` nodes into a reading past the deepest a chain of them may
/// be. It is the one bound on how deep a reading goes, asked wherever one goes a node
/// deeper: to read an input, to work out a setting that something moves, to recall what
/// was remembered, and to look through a node's inputs for how it moves and how fast.
/// A walk can be handed parts assembled without finishing a project, whose nodes may
/// read each other round, and this is what brings it to an end there.
pub(crate) fn within(depth: usize) -> Result<(), Unread> {
    match depth < MAX_DEPTH {
        true => Ok(()),
        false => Err(Mistyped::TooDeep.into()),
    }
}

/// The most one reading may cost, in units of the count. A reading is what a lane or an
/// audition plays at a step, with everything read for it; a step of a node, or a curve
/// at a point, read for itself; where a stream's clocks are at a time; and the tempo,
/// or where one target is, at a moment. The limit is for each reading, so a step of a
/// song may count up to its lanes × the limit for its notes, and as much again for the
/// tempo and for each part of the sound that moves; a filter that follows a node reads
/// up to 64 steps of it besides. It bounds the work and says nothing of how long a unit
/// takes, which is the machine's.
pub const MOST_WORK: u64 = 1 << 16;

/// Why a node could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    /// The graph does not hold together where it was read.
    Mistyped(Mistyped),
    /// A node was asked for something its kind does not yield.
    Kind(NodeId),
    /// What moves a target reads the target, through a curve that a setting of the
    /// target moves in turn, so it has no one value.
    Circular(Target),
    /// A node strikes more than [`MOST_STRUCK`] in one step.
    Crowded(NodeId),
    /// The reading costs more than [`MOST_WORK`]: the node is the one being read when
    /// its count passed it.
    TooCostly(NodeId),
    /// A stage reads its input at earlier steps, and the stretches that lead to it come
    /// to more than a clock counts, so where those steps lie in the song is not known.
    Unplaced(NodeId),
    /// A node comes round less often than the steps of a stream count to: once in
    /// more than `i64::MAX` steps.
    TooLong(NodeId),
}

impl From<Mistyped> for Unread {
    fn from(why: Mistyped) -> Self {
        Self::Mistyped(why)
    }
}

/// Whose settings a reading takes as the song goes by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Whose<'a> {
    /// The song's alone, at no step of it: a node read for itself.
    Alone,
    /// Whatever holds at each song step.
    Song,
    /// What an item is played in, from the first song step it shows at. Nothing of it
    /// is read from before that step.
    Item { laid: Laid<'a>, from: u32 },
    /// Whatever holds at each song step, for a node launched over the song: its degree
    /// notes follow the harmony there as an item's do.
    Launch { node: NodeId },
}

/// Where a node is read: whose settings hold, and at which step of the song.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place<'a> {
    pub(crate) scope: Scope<'a>,
    /// Nothing when the node is read for itself, apart from the song.
    pub(crate) song_step: Option<u64>,
    /// How many degrees the harmony moves degree notes here.
    pub(crate) harmony: i32,
}

impl Place<'_> {
    fn instance(&self) -> Option<InstanceId> {
        self.scope.within().map(|placed| placed.instance.id)
    }
}

/// What the notes of a chain take from the song around them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Taken {
    /// The harmony: not taken by a chain with a stage that follows a curve of its own.
    pub(crate) harmony: bool,
    /// The feel: not taken by a chain with a stage that swings it already.
    pub(crate) feel: bool,
}

/// A place, and how to find the one a step before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seat<'a> {
    pub(crate) whose: Whose<'a>,
    pub(crate) place: Place<'a>,
    /// Where the steps of the node read here lie on the song's clock: none apart from
    /// the song, and none where the stretches that lead to it come to more than a clock
    /// counts.
    pub(crate) clock: Option<Clock>,
}

/// Where the steps of a node lie on the song's clock: its time `t` lies at song time
/// `(num * t + add) / den`, exactly. The node a song step is read for lies a step for a
/// step; a stage that changes time reads what it is made from on a clock of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Clock {
    num: i128,
    add: i128,
    den: i128,
}

impl Clock {
    /// The largest term a clock keeps, so that placing any step on it is counted
    /// exactly.
    const MOST: i128 = 1 << 62;

    /// The clock of a node whose step `step` is read at song step `song_step`.
    fn at(step: i64, song_step: u64) -> Option<Self> {
        Self::kept(1, i128::from(song_step) - i128::from(step), 1)
    }

    /// A clock in lowest terms, or nothing past what a clock keeps.
    fn kept(num: i128, add: i128, den: i128) -> Option<Self> {
        let shared = clock::gcd(num.unsigned_abs(), add.unsigned_abs());
        let shared = clock::gcd(shared, den.unsigned_abs()).max(1);
        // Never more than the least of the three, and none is past an `i128`.
        let shared = shared as i128;
        let (num, add, den) = (num / shared, add / shared, den / shared);
        let within = |term: i128| term.abs() <= Self::MOST;
        (within(num) && within(add) && within(den) && den > 0).then_some(Self { num, add, den })
    }

    /// The clock of what is read `by` steps later than this node is at.
    fn moved(self, by: i64) -> Option<Self> {
        let add = self
            .add
            .checked_sub(self.num.checked_mul(i128::from(by))?)?;
        Self::kept(self.num, add, self.den)
    }

    /// The clock of what a stretch of `num / den` reads: its time is this one's, times
    /// `num / den`.
    fn stretched(self, num: u32, den: u32) -> Option<Self> {
        let (num_by, den_by) = (i128::from(num.max(1)), i128::from(den.max(1)));
        let num = self.num.checked_mul(den_by)?;
        let add = self.add.checked_mul(num_by)?;
        let den = self.den.checked_mul(num_by)?;
        Self::kept(num, add, den)
    }

    /// The clock of what a reversal reads in a pass that starts its step `k` at this
    /// clock's step `about - k`.
    fn reversed(self, about: i64) -> Option<Self> {
        let add = self
            .add
            .checked_add(self.num.checked_mul(i128::from(about))?)?;
        Self::kept(-self.num, add, self.den)
    }

    /// The song step the start of step `step` of the node is heard in. Nothing before
    /// the song.
    fn song_step(&self, step: i64) -> Option<u64> {
        // Every term is within `MOST`, so this is counted exactly.
        let time = self.num * i128::from(step) + self.add;
        u64::try_from(time.div_euclid(self.den)).ok()
    }
}

impl<'a> Seat<'a> {
    /// The seat a reading of a node at `step` begins in: the node lies a step for a step
    /// on the song from there, and apart from the song nowhere on it.
    fn rooted(&self, step: i64) -> Self {
        let clock = self
            .place
            .song_step
            .and_then(|song_step| Clock::at(step, song_step));
        Self { clock, ..*self }
    }

    /// The seat of what is read `by` steps later than the node read here.
    pub(crate) fn moved(&self, by: i64) -> Self {
        let clock = self.clock.and_then(|clock| clock.moved(by));
        Self { clock, ..*self }
    }

    /// The seat of what a stretch of `num / den` read here reads.
    pub(crate) fn stretched(&self, num: u32, den: u32) -> Self {
        let clock = self.clock.and_then(|clock| clock.stretched(num, den));
        Self { clock, ..*self }
    }

    /// The seat of what a reversal read here reads, in the pass it turns about `about`.
    fn reversed(&self, about: Option<i64>) -> Self {
        let clock = self
            .clock
            .zip(about)
            .and_then(|(clock, about)| clock.reversed(about));
        Self { clock, ..*self }
    }
}

/// Whose reading it is, as far as it decides the seat a step before and whether there
/// is one: an item by which it is, where it lies and the step it first shows at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Reader {
    Alone,
    Song,
    Item {
        item: ItemId,
        within: Option<InstanceId>,
        from: u32,
    },
    Launch(NodeId),
}

impl Whose<'_> {
    fn reader(&self) -> Reader {
        match *self {
            Self::Alone => Reader::Alone,
            Self::Song => Reader::Song,
            Self::Item { laid, from } => Reader::Item {
                item: laid.item().id(),
                within: laid.within().map(|placed| placed.instance.id),
                from,
            },
            Self::Launch { node } => Reader::Launch(node),
        }
    }
}

/// What a memo of a stream is kept under: the node, its step, and everything about the
/// seat that can change what is read there or carried into it from the step before.
/// The scope and the harmony of a seat are not kept apart: `Walk::seat` finds both
/// from whose reading it is, its instance and its song step, which are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Remembered {
    node: NodeId,
    step: i64,
    song_step: Option<u64>,
    instance: Option<InstanceId>,
    reader: Reader,
    clock: Option<Clock>,
}

impl Remembered {
    /// The song step its seat is at: none apart from the song.
    pub(crate) fn song_step(&self) -> Option<u64> {
        self.song_step
    }
}

/// What a node yields, and what is particular to reading it.
pub(crate) trait Yield<'a>: Sized {
    /// When it is read: a point of time for a curve, a step for a stream.
    type When: Copy;

    /// The step a reading falls in.
    fn step(when: Self::When) -> i64;

    /// The same reading so many steps on.
    fn moved(when: Self::When, steps: i64) -> Self::When;

    /// The same reading at another step, as far into it.
    fn moved_to(when: Self::When, step: i64) -> Self::When;

    /// A reading's place on the clock of what is read, in steps.
    fn time(when: Self::When) -> f64;

    /// What a trail of readings shows of this one.
    fn seen(&self) -> Seen<'a>;

    /// Whether it is more than one reading may be: more struck in a step than
    /// [`MOST_STRUCK`].
    fn crowded(&self) -> bool {
        false
    }

    /// How many notes or hits it holds, each of which a reading pays for.
    fn struck(&self) -> u64 {
        0
    }

    /// What was read here before, when that is kept.
    fn recalled(
        _walk: &Walk<'a>,
        _key: (NodeId, Self::When),
        _seat: &Seat<'a>,
    ) -> Option<Kept<Self>> {
        None
    }

    /// Keeps what was read here, with what it cost and how deep it reached.
    fn kept(
        &self,
        _walk: &mut Walk<'a>,
        _key: (NodeId, Self::When),
        _seat: &Seat<'a>,
        _cost: (u64, usize),
    ) {
    }

    /// The reading in the order it is given in.
    fn ordered(self) -> Self {
        self
    }

    /// What a node that is no transform yields.
    fn written(
        walk: &mut Walk<'a>,
        id: NodeId,
        body: &'a Body,
        when: Self::When,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Self, Unread>;

    /// `main` stretched by `num / den`.
    fn stretched(
        walk: &mut Walk<'a>,
        main: NodeId,
        by: (u16, u16),
        when: Self::When,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Self, Unread>;

    /// Its input played backwards over its `period`.
    fn reversed(
        walk: &mut Walk<'a>,
        main: NodeId,
        period: i64,
        when: Self::When,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Self, Unread>;

    /// A stage that does more than change when its input is read.
    fn staged(
        walk: &mut Walk<'a>,
        stage: Stage<'a>,
        when: Self::When,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Self, Unread>;
}

/// A transform where the graph has it: the node, its settings and its inputs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stage<'a> {
    pub(crate) id: NodeId,
    pub(crate) transform: &'a Transform,
    pub(crate) main: NodeId,
    pub(crate) sides: &'a [NodeId],
}

impl Stage<'_> {
    /// One of its side inputs, which a graph that holds together has.
    pub(crate) fn side(&self, index: usize) -> Result<NodeId, Unread> {
        let side = self.sides.get(index).copied();
        side.ok_or(Unread::Kind(self.id))
    }
}

/// A reading of one project: its nodes, what moves its parameters, and what hands hold.
pub struct Walk<'a> {
    pub(crate) parts: Parts<'a>,
    /// How many steps the song is.
    pub(crate) steps: u64,
    /// What every lane plays once the song's sheets lie over one another.
    pub(crate) lay: Lay<'a>,
    pub(crate) grooves: &'a GrooveBank,
    /// Where along its dial a hand holds each target, the last said first to count.
    pub(crate) held: &'a [(Target, f32)],
    resolved: HashMap<(NodeId, Option<InstanceId>), Resolved>,
    taken: HashMap<(NodeId, Option<InstanceId>), Taken>,
    /// How each node's curve moves in each instance, and how many nodes past it the
    /// deepest that was looked through lies.
    modes: HashMap<(NodeId, Option<InstanceId>), (ValueMode, usize)>,
    /// The control of a rack each control stage has been found to name, or that it
    /// names none.
    pub(crate) named: HashMap<(RackId, NodeId), Option<Control>>,
    /// The notes and hits read at a step of a node, and the settings of a stage at a
    /// song step, as far as they are remembered.
    pub(crate) memory: Memory<'a>,
    /// What the reading being made has cost so far: none while none is.
    spent: Option<u64>,
    /// The most a reading may cost.
    pub(crate) most_work: u64,
    /// The most readings deep the reading being made has gone.
    deepest: usize,
    /// The targets whose place is being worked out, the outermost first.
    pub(crate) moving: Vec<Target>,
    /// Every reading of a node made, while they are being noted.
    pub(crate) trail: Option<Trail<'a>>,
    /// The song step asked for last and what holds there, as the model found it by
    /// searching the song's instances.
    found: Option<(u64, Scope<'a>)>,
}

/// How many steps of what a node is made from pass in one of its own: so many over so
/// many, in lowest terms, neither of them nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rate {
    num: u128,
    den: u128,
}

impl Rate {
    /// A step for a step.
    pub(crate) const UNITY: Self = Self { num: 1, den: 1 };
    /// Two steps in one.
    pub(crate) const DOUBLE: Self = Self { num: 2, den: 1 };
    /// A step in two.
    pub(crate) const HALF: Self = Self { num: 1, den: 2 };

    /// This rate stretched again, `by` steps over `over`. Nothing when either is
    /// nothing, or when the two together are more than the numbers here hold.
    fn then(self, by: u16, over: u16) -> Option<Self> {
        let num = self.num.checked_mul(u128::from(by))?;
        let den = self.den.checked_mul(u128::from(over))?;
        let (mut shared, mut rest) = (num, den);
        while rest != 0 {
            (shared, rest) = (rest, shared % rest);
        }
        (num != 0 && den != 0).then(|| Self {
            num: num / shared,
            den: den / shared,
        })
    }
}

impl<'a> Walk<'a> {
    /// A reading of `parts` with nothing held by hand.
    pub fn new(parts: Parts<'a>, grooves: &'a GrooveBank) -> Self {
        Self::holding(parts, grooves, &[])
    }

    /// A reading of `parts` with hands holding some targets where they are, each from
    /// nothing to one along its dial. Of two for one target the later counts.
    pub fn holding(parts: Parts<'a>, grooves: &'a GrooveBank, held: &'a [(Target, f32)]) -> Self {
        let steps = parts.steps();
        Self {
            parts,
            steps,
            lay: parts.arrangement.lay(steps),
            grooves,
            held,
            resolved: HashMap::new(),
            taken: HashMap::new(),
            modes: HashMap::new(),
            named: HashMap::new(),
            memory: Memory::default(),
            spent: None,
            most_work: MOST_WORK,
            deepest: 0,
            moving: Vec::new(),
            trail: None,
            found: None,
        }
    }

    /// How many steps the song is.
    pub(crate) fn steps(&self) -> u64 {
        self.steps
    }

    /// The seat a reading takes at a song step. Nothing where `whose` has none: an
    /// item before the first step it shows at.
    pub fn seat(&mut self, whose: Whose<'a>, song_step: u64) -> Result<Option<Seat<'a>>, Unread> {
        let place = |scope, harmony| Place {
            scope,
            song_step: Some(song_step),
            harmony,
        };
        let (scope, played) = match whose {
            Whose::Alone => return Ok(Some(self.alone())),
            Whose::Song => return Ok(Some(self.song_seat(song_step))),
            Whose::Item { from, .. } if song_step < u64::from(from) => return Ok(None),
            Whose::Item { laid, .. } => {
                let played = laid.item().play().map(|play| play.node);
                (self.parts.scope_of(&laid, song_step), played)
            }
            Whose::Launch { node } => (self.scope_at(song_step), Some(node)),
        };
        let follows = played.is_some_and(|node| self.takes(node, &scope).harmony);
        let followed = scope.harmony().filter(|_| follows);
        let harmony = match followed {
            Some((curve, origin)) => {
                let seat = Seat {
                    whose: Whose::Song,
                    place: place(scope, 0),
                    clock: None,
                };
                let time = song_step.saturating_sub(u64::from(origin)) as f64;
                // A curve of degrees reads whole.
                let degrees: f32 = self.read(curve, time, &seat, 0)?;
                degrees as i32
            }
            None => 0,
        };
        let place = place(scope, harmony);
        Ok(Some(Seat {
            whose,
            place,
            clock: None,
        }))
    }

    /// The seat everything sounding at a song step is read in.
    pub(crate) fn song_seat(&mut self, song_step: u64) -> Seat<'a> {
        Seat {
            whose: Whose::Song,
            place: Place {
                scope: self.scope_at(song_step),
                song_step: Some(song_step),
                harmony: 0,
            },
            clock: None,
        }
    }

    /// What holds at a song step: in the instance it is in, or the song's settings alone
    /// between instances. The model searches the song's instances for it, once for
    /// each song step asked for in turn: everything read at one song step asks again.
    pub(crate) fn scope_at(&mut self, song_step: u64) -> Scope<'a> {
        match self.found {
            Some((found, scope)) if found == song_step => scope,
            _ => {
                let scope = self.parts.scope_at(song_step);
                self.found = Some((song_step, scope));
                scope
            }
        }
    }

    /// What the notes a node sounds where a scope holds take from the song around them.
    /// Every stage the notes pass is asked, whichever input they come by, and a stage
    /// switched off does not count.
    pub(crate) fn takes(&mut self, node: NodeId, scope: &Scope<'a>) -> Taken {
        let key = (node, scope.within().map(|placed| placed.instance.id));
        if let Some(&taken) = self.taken.get(&key) {
            return taken;
        }
        let mut taken = Taken {
            harmony: true,
            feel: true,
        };
        let (mut seen, mut ahead) = (Vec::new(), vec![node]);
        while let Some(next) = ahead.pop() {
            let Ok(id) = self.stood_in(next, scope) else {
                continue;
            };
            let body = self.parts.nodes.get(id).map(|node| node.body());
            let Some(body) = body.filter(|_| !seen.contains(&id)) else {
                continue;
            };
            seen.push(id);
            match body {
                Body::Apply {
                    transform: Transform::Follow,
                    bypassed: false,
                    ..
                } => taken.harmony = false,
                Body::Apply {
                    transform: Transform::Swing { .. },
                    bypassed: false,
                    ..
                } => taken.feel = false,
                _ => {}
            }
            ahead.extend(body.carried());
        }
        self.taken.insert(key, taken);
        taken
    }

    /// The seat of a node read for itself, apart from the song.
    pub fn alone(&self) -> Seat<'a> {
        Seat {
            whose: Whose::Alone,
            place: Place {
                scope: self.parts.song_scope(),
                song_step: None,
                harmony: 0,
            },
            clock: None,
        }
    }

    /// The seat the stage `stage` reads the step of its input before `step` in.
    pub(crate) fn before(
        &mut self,
        stage: NodeId,
        seat: &Seat<'a>,
        step: i64,
    ) -> Result<Option<Seat<'a>>, Unread> {
        self.back(stage, seat, step, 1)
    }

    /// The seat the stage `stage`, read in `seat`, reads step `step - steps` of its
    /// input in: the seat of the song step that step lies in on the input's clock, for
    /// the same reader. The same seat for a step in the same song step and apart from
    /// the song, and none before the song or before the reader's first step. However
    /// many ways a step is reached, it is read in the one seat.
    pub(crate) fn back(
        &mut self,
        stage: NodeId,
        seat: &Seat<'a>,
        step: i64,
        steps: u64,
    ) -> Result<Option<Seat<'a>>, Unread> {
        if steps == 0 || seat.place.song_step.is_none() {
            return Ok(Some(*seat));
        }
        let clock = seat.clock.ok_or(Unread::Unplaced(stage))?;
        let earlier = i64::try_from(steps)
            .ok()
            .and_then(|by| step.checked_sub(by));
        let Some(song_step) = earlier.and_then(|earlier| clock.song_step(earlier)) else {
            return Ok(None);
        };
        if seat.place.song_step == Some(song_step) {
            return Ok(Some(*seat));
        }
        let found = self.seat(seat.whose, song_step)?;
        Ok(found.map(|found| Seat {
            clock: seat.clock,
            ..found
        }))
    }

    /// The node read wherever `id` is named where a scope holds: the end of the chain of
    /// stand-ins from it, which holds no more than [`MAX_CHAIN`].
    pub(crate) fn stood_in(&self, id: NodeId, scope: &Scope<'a>) -> Result<NodeId, Unread> {
        let mut read = id;
        for _ in 0..=MAX_CHAIN {
            match scope.stand_in(read) {
                Some(stand_in) => read = stand_in,
                None => return Ok(read),
            }
        }
        Err(Mistyped::LongChain.into())
    }

    /// What a node yields in a place and how it comes round there.
    pub(crate) fn resolved(&mut self, id: NodeId, place: &Place<'a>) -> Result<Resolved, Unread> {
        let key = (id, place.instance());
        if let Some(&resolved) = self.resolved.get(&key) {
            return Ok(resolved);
        }
        let scope = place.scope;
        let nodes = self.parts.nodes;
        let resolved = nodes.resolve_where(id, |node| scope.stand_in(node))?;
        self.resolved.insert(key, resolved);
        Ok(resolved)
    }

    /// How many steps a node takes to come round in a place, counted as the steps of a
    /// stream are.
    pub(crate) fn period(&mut self, id: NodeId, place: &Place<'a>) -> Result<i64, Unread> {
        let period = self.resolved(id, place)?.period.max(1);
        i64::try_from(period).map_err(|_| Unread::TooLong(id))
    }

    /// The body of the node read wherever `id` is named in a place, `depth` nodes into
    /// what asks for it.
    fn body_in(&self, id: NodeId, place: &Place<'a>, depth: usize) -> Result<&'a Body, Unread> {
        within(depth)?;
        let read = self.stood_in(id, &place.scope)?;
        let node = self.parts.nodes.get(read).ok_or(Mistyped::Missing(read))?;
        Ok(node.body())
    }

    /// Whether a curve moves between its points in a place, or holds each until the
    /// next. A stage that changes time keeps what its input does, and one that plays
    /// several inputs moves if any of them does. It is the node's own, worked out from
    /// the node however deep the reading that asks.
    pub(crate) fn mode(&mut self, id: NodeId, place: &Place<'a>) -> Result<ValueMode, Unread> {
        self.mode_within(id, place, 0).map(|(mode, _)| mode)
    }

    /// [`Walk::mode`] of a node `depth` nodes into the one it is worked out for, and
    /// how many nodes past it the deepest it looks through lies. What was worked out
    /// before is refused where working it out again would go too deep, so it is the
    /// same whichever node asked first.
    fn mode_within(
        &mut self,
        id: NodeId,
        place: &Place<'a>,
        depth: usize,
    ) -> Result<(ValueMode, usize), Unread> {
        let key = (id, place.instance());
        if let Some(&(mode, reach)) = self.modes.get(&key) {
            within(depth.saturating_add(reach))?;
            return Ok((mode, reach));
        }
        let worked = match self.body_in(id, place, depth)? {
            Body::Values { mode, .. } => (*mode, 0),
            body @ Body::Apply { .. } => {
                let (mut mode, mut reach) = (ValueMode::Hold, 0);
                for input in body.carried() {
                    let (theirs, below) = self.mode_within(input, place, depth + 1)?;
                    if theirs == ValueMode::Ramp {
                        mode = ValueMode::Ramp;
                    }
                    reach = reach.max(below + 1);
                }
                (mode, reach)
            }
            _ => (ValueMode::Hold, 0),
        };
        self.modes.insert(key, worked);
        Ok(worked)
    }

    /// How many steps of what a node is made from pass in one of its own, in a place:
    /// the stretches along its main input, one after another. A stage switched off
    /// stretches nothing. Nothing when they come to more than a [`Rate`] holds.
    pub(crate) fn rate(&self, id: NodeId, place: &Place<'a>) -> Result<Option<Rate>, Unread> {
        self.rate_within(id, place, 0)
    }

    /// [`Walk::rate`], `depth` nodes into the node it is worked out for.
    fn rate_within(
        &self,
        id: NodeId,
        place: &Place<'a>,
        depth: usize,
    ) -> Result<Option<Rate>, Unread> {
        let Body::Apply {
            transform,
            bypassed,
            main,
            ..
        } = self.body_in(id, place, depth)?
        else {
            return Ok(Some(Rate::UNITY));
        };
        let Some(rate) = self.rate_within(*main, place, depth + 1)? else {
            return Ok(None);
        };
        Ok(match transform {
            Transform::TimeScale { num: by, den: over } if !bypassed => rate.then(*by, *over),
            _ => Some(rate),
        })
    }

    /// What a stretch of `by` whose input is `main`, `depth` nodes into a reading,
    /// reads: looking through every stretch directly inside it and every stage switched
    /// off on the way, the node it comes to and the one stretch they come to together,
    /// as far as that is counted in a stretch's terms. What it reads is placed by that
    /// one stretch, exactly, and the stretches between are not read.
    pub(crate) fn stretch_through(
        &self,
        main: NodeId,
        (num, den): (u16, u16),
        place: &Place<'a>,
        depth: usize,
    ) -> Result<Through, Unread> {
        let mut through = Through {
            read: main,
            num: u32::from(num.max(1)),
            den: u32::from(den.max(1)),
            depth,
        };
        loop {
            match self.body_in(through.read, place, through.depth)? {
                Body::Apply {
                    bypassed: true,
                    main,
                    ..
                } => through.read = *main,
                Body::Apply {
                    transform: Transform::TimeScale { num, den },
                    main,
                    ..
                } => match through.by(*num, *den) {
                    Some((num, den)) => {
                        (through.num, through.den) = (num, den);
                        through.read = *main;
                    }
                    None => return Ok(through),
                },
                _ => return Ok(through),
            }
            through.depth += 1;
        }
    }

    /// Makes a reading under the limit of work, or as part of the one being made.
    pub(crate) fn budgeted<R>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<R, Unread>,
    ) -> Result<R, Unread> {
        if self.spent.is_some() {
            return read(self);
        }
        self.spent = Some(0);
        let read = read(self);
        self.spent = None;
        read
    }

    /// What the reading being made has cost so far.
    fn spent(&self) -> u64 {
        self.spent.unwrap_or_default()
    }

    /// Counts work done while reading `node`, and refuses the reading when its count
    /// passes the limit.
    pub(crate) fn spend(&mut self, cost: u64, node: NodeId) -> Result<(), Unread> {
        let spent = self.spent().saturating_add(cost);
        self.spent = Some(spent);
        match spent > self.most_work {
            true => Err(Unread::TooCostly(node)),
            false => Ok(()),
        }
    }

    /// Notes that a reading has gone `depth` readings deep.
    pub(crate) fn reached(&mut self, depth: usize) {
        self.deepest = self.deepest.max(depth);
    }

    /// Whether what was remembered, read again `depth` readings deep, would be read: it
    /// would reach no deeper than a reading may, and its cost would fit.
    fn recallable<T>(&self, kept: &Kept<T>, depth: usize) -> bool {
        let fits = self.spent().saturating_add(kept.cost) <= self.most_work;
        fits && within(depth.saturating_add(kept.reach)).is_ok()
    }

    /// Does some work `depth` readings deep, and says what it cost and how much deeper
    /// it reached.
    fn measured<R>(
        &mut self,
        depth: usize,
        work: impl FnOnce(&mut Self) -> Result<R, Unread>,
    ) -> Result<(R, (u64, usize)), Unread> {
        let (before, outer) = (self.spent(), std::mem::replace(&mut self.deepest, depth));
        let done = work(self);
        let reach = self.deepest.saturating_sub(depth);
        self.deepest = self.deepest.max(outer);
        Ok((done?, (self.spent().saturating_sub(before), reach)))
    }

    /// One of a stage's settings in a place: what moves it there, or what is written, or
    /// where it rests, each a value its measure holds. `depth` is how many readings in
    /// it is asked for.
    pub(crate) fn setting(
        &mut self,
        id: NodeId,
        param: NodeParam,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<f32, Unread> {
        if self.spent.is_none() {
            return self.budgeted(|walk| walk.setting(id, param, seat, depth));
        }
        let song_step = seat.place.song_step;
        let recalled = self
            .moving
            .is_empty()
            .then(|| self.memory.setting(id, param, song_step))
            .flatten();
        if let Some(kept) = recalled.filter(|kept| self.recallable(kept, depth)) {
            let (value, cost, reach) = (kept.read, kept.cost, kept.reach);
            self.spend(cost, id)?;
            self.reached(depth + reach);
            return Ok(value);
        }
        let address = cadence_model::address::Address::Node { node: id, param };
        let (value, cost) = self.measured(depth, |walk| {
            walk.value_in(address, song_step.into(), depth)
        })?;
        let value = value.unwrap_or(param.spec().default());
        let (cost, reach) = cost;
        let kept = Kept {
            read: value,
            cost,
            reach,
        };
        self.memory.keep_setting((id, param), song_step, kept);
        Ok(value)
    }

    /// Reads a node. Every reading of every node is made here, which is what lets a
    /// trail of them be kept, and what counts the work of each.
    pub(crate) fn read<Y: Yield<'a>>(
        &mut self,
        id: NodeId,
        when: Y::When,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Y, Unread> {
        if self.spent.is_none() {
            return self.budgeted(|walk| walk.read(id, when, seat, depth));
        }
        within(depth)?;
        let asked = id;
        let id = self.stood_in(id, &seat.place.scope)?;
        let rooted;
        let seat = match depth {
            // A reading begins here: the node read lies a step for a step on the song.
            0 => {
                rooted = seat.rooted(Y::step(when));
                &rooted
            }
            _ => seat,
        };
        let noted = self.trail.as_mut();
        let noted = noted.map(|trail| trail.begin(asked, id, Y::time(when)));
        let recalled = Y::recalled(self, (id, when), seat);
        let recalled = recalled.filter(|kept| self.recallable(kept, depth));
        let again = recalled.is_some();
        let read = match recalled {
            Some(kept) => self.spend(kept.cost, id).map(|()| {
                self.reached(depth + kept.reach);
                kept.read
            }),
            None => self.fresh(id, when, seat, depth),
        };
        if let (Some(trail), Some(noted)) = (self.trail.as_mut(), noted) {
            trail.end(noted, read.as_ref().map(Y::seen).map_err(|why| *why), again);
        }
        read
    }

    /// Reads a node afresh, and keeps it with what it cost.
    fn fresh<Y: Yield<'a>>(
        &mut self,
        id: NodeId,
        when: Y::When,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Y, Unread> {
        let (read, cost) = self.measured(depth, |walk| {
            walk.spend(1, id)?;
            let read = walk.made::<Y>(id, when, seat, depth)?.ordered();
            if read.crowded() {
                return Err(Unread::Crowded(id));
            }
            walk.spend(read.struck(), id)?;
            Ok(read)
        })?;
        read.kept(self, (id, when), seat, cost);
        Ok(read)
    }

    /// Reads a node that was not read here before.
    fn made<Y: Yield<'a>>(
        &mut self,
        id: NodeId,
        when: Y::When,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Y, Unread> {
        let node = self.parts.nodes.get(id).ok_or(Mistyped::Missing(id))?;
        let deeper = depth + 1;
        let read = match node.body() {
            Body::Apply {
                bypassed: true,
                main,
                ..
            } => self.read(*main, when, seat, deeper)?,
            Body::Apply {
                transform,
                main,
                sides,
                ..
            } => match transform {
                Transform::Shift { .. } => {
                    // Whole, as its measure holds it.
                    let steps = self.setting(id, NodeParam::ShiftSteps, seat, deeper)? as i64;
                    self.read(*main, Y::moved(when, -steps), &seat.moved(-steps), deeper)?
                }
                Transform::Every { interval } => {
                    let period = self.period(*main, &seat.place)?;
                    let other = clock::alternates(Y::step(when), period, *interval);
                    let stage = Stage {
                        id,
                        transform,
                        main: *main,
                        sides,
                    };
                    let input = if other { stage.side(0)? } else { *main };
                    self.read(input, when, seat, deeper)?
                }
                Transform::Concat => {
                    let inputs = std::iter::once(main).chain(sides);
                    let mut lengths = Vec::with_capacity(sides.len() + 1);
                    for &input in inputs.clone() {
                        lengths.push(self.period(input, &seat.place)?);
                    }
                    let joined = clock::joined(Y::step(when), &lengths);
                    let (index, into) = joined.ok_or(Unread::TooLong(id))?;
                    let input = inputs.copied().nth(index).unwrap_or(*main);
                    let seat = seat.moved(into.saturating_sub(Y::step(when)));
                    self.read(input, Y::moved_to(when, into), &seat, deeper)?
                }
                Transform::TimeScale { num, den } => {
                    Y::stretched(self, *main, (*num, *den), when, seat, deeper)?
                }
                Transform::Reverse => {
                    let period = self.period(*main, &seat.place)?;
                    // A pass is mirrored on itself, a step's start on a step's start:
                    // step `k` of the input starts step `about - k` of the stage.
                    let pass = clock::pass(Y::step(when), period);
                    let about = pass
                        .checked_mul(2)
                        .and_then(|twice| twice.checked_add(1))
                        .and_then(|turns| turns.checked_mul(period))
                        .and_then(|end| end.checked_sub(1));
                    let seat = seat.reversed(about);
                    Y::reversed(self, *main, period, when, &seat, deeper)?
                }
                Transform::Follow
                | Transform::Mask
                | Transform::Transpose { .. }
                | Transform::Velocity { .. }
                | Transform::Shape
                | Transform::Control { .. }
                | Transform::NotesFromValues { .. }
                | Transform::Swing { .. }
                | Transform::Ratchet { .. }
                | Transform::Chance { .. }
                | Transform::Arp { .. }
                | Transform::RangeFold { .. }
                | Transform::Stack => {
                    let stage = Stage {
                        id,
                        transform,
                        main: *main,
                        sides,
                    };
                    Y::staged(self, stage, when, seat, deeper)?
                }
            },
            body @ (Body::Notes { .. }
            | Body::Rhythm { .. }
            | Body::Values { .. }
            | Body::SeededValues { .. }
            | Body::Euclidean { .. }
            | Body::Variation { .. }) => Y::written(self, id, body, when, seat, deeper)?,
        };
        Ok(read)
    }
}

/// What a stretch reads, looking through the stretches directly inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Through {
    /// The node read.
    pub(crate) read: NodeId,
    /// The one stretch the stretches come to, in lowest terms.
    pub(crate) num: u32,
    pub(crate) den: u32,
    /// How many nodes into the reading the node read is.
    pub(crate) depth: usize,
}

impl Through {
    /// This stretch with a stretch of `num / den` inside it, in lowest terms, while
    /// that is counted in a stretch's terms.
    fn by(&self, num: u16, den: u16) -> Option<(u32, u32)> {
        let num = u128::from(self.num) * u128::from(num.max(1));
        let den = u128::from(self.den) * u128::from(den.max(1));
        let shared = clock::gcd(num, den);
        let num = u32::try_from(num / shared).ok()?;
        let den = u32::try_from(den / shared).ok()?;
        Some((num, den))
    }
}

#[cfg(test)]
impl Walk<'_> {
    /// Makes a reading under the limit, and says what it cost.
    pub(crate) fn costed<R>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<R, Unread>,
    ) -> (Result<R, Unread>, u64) {
        let outer = self.spent.replace(0);
        let read = read(self);
        let cost = self.spent();
        self.spent = outer;
        (read, cost)
    }
}

/// The key a stream read at a step in a seat is remembered under.
pub(crate) fn remembered(node: NodeId, step: i64, seat: &Seat<'_>) -> Remembered {
    let place = &seat.place;
    Remembered {
        node,
        step,
        song_step: place.song_step,
        instance: place.instance(),
        reader: seat.whose.reader(),
        clock: seat.clock,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{
        band, curve, degree, degrees, in_instance, in_section, instance, item, key, n, node, notes,
        rhythm, section, song, stage, unfinished, LANE,
    };
    use crate::notes::Sounding;
    use crate::song::{Player, Uncompiled, Unplayed};
    use crate::stream::Hit;
    use cadence_id::id;
    use cadence_model::arrangement::item::Play;
    use cadence_model::arrangement::section::Setting;
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::project::{Edit, Project};
    use cadence_model::song::Edit as Song;
    use cadence_music::curve::ValueMode;
    use cadence_music::note::NoteGate;
    use cadence_music::pitch::Pitch;
    use cadence_music::scale::Scale;
    use cadence_notation::name;
    use cadence_sound::mixer::LiveFlags;

    #[test]
    fn a_node_is_read_as_what_stands_in_for_it_where_an_instance_says_so() {
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, notes(1, &[(0, degree(5))])),
            (3, stage(Transform::Transpose { semitones: 12 }, 1, &[])),
        ];
        let stand_in = Setting::StandIn {
            node: n(1),
            stand_in: Some(n(2)),
        };
        let edits = [section(1, 4), instance(1, 1, 8), in_instance(1, stand_in)];
        let project = song(nodes).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let mut sounded = |song_step: u64| {
            let seat = walk.seat(Whose::Song, song_step).unwrap().unwrap();
            let read = walk.notes(n(3), song_step as i64, &seat).unwrap();
            read[0].sounded().lead().pitch.get()
        };
        assert_eq!((sounded(7), sounded(8), sounded(12)), (72, 79, 72));
        // A trail says both which node was asked for and which was read in its place.
        let seat = walk.seat(Whose::Song, 8).unwrap().unwrap();
        let (_, trail) = walk.traced(|walk| walk.notes(n(3), 8, &seat));
        let read: Vec<_> = trail.iter().map(|read| (read.asked, read.node)).collect();
        assert_eq!(read, [(n(3), n(3)), (n(1), n(2))]);
    }

    #[test]
    fn a_chain_of_as_many_stand_ins_as_a_project_holds_is_read_to_its_end() {
        for links in [MAX_CHAIN - 1, MAX_CHAIN] {
            // Each node of the chain is the first degree but its end, the fifth.
            let end = links as u64 + 1;
            let written = |at| match at == end {
                true => degree(5),
                false => degree(1),
            };
            let nodes = (1..=end).map(|at| (at, notes(1, &[(0, written(at))])));
            let stand_in = |at: u64| {
                in_instance(
                    1,
                    Setting::StandIn {
                        node: n(at),
                        stand_in: Some(n(at + 1)),
                    },
                )
            };
            let edits = [section(1, 4), instance(1, 1, 8)]
                .into_iter()
                .chain((1..end).map(stand_in));
            let project = song(nodes).edited(edits).unwrap();
            let grooves = GrooveBank::empty();
            let mut walk = Walk::new(project.parts(), &grooves);
            let seat = walk.seat(Whose::Song, 8).unwrap().unwrap();
            let read = walk.notes(n(1), 8, &seat).unwrap();
            assert_eq!(read[0].sounded().lead().pitch.get(), 67, "{links}");
        }
    }

    #[test]
    fn a_chain_of_stand_ins_past_what_a_project_holds_is_refused_as_too_long() {
        let end = MAX_CHAIN as u64 + 2;
        let nodes = (1..=end).map(|at| (at, notes(1, &[(0, degree(1))])));
        let stand_in = |at: u64| {
            in_instance(
                1,
                Setting::StandIn {
                    node: n(at),
                    stand_in: Some(n(at + 1)),
                },
            )
        };
        let edits = [section(1, 4), instance(1, 1, 8)]
            .into_iter()
            .chain((1..end).map(stand_in));
        let draft = unfinished(&song(nodes), edits);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(draft.parts(), &grooves);
        let seat = walk.seat(Whose::Song, 8).unwrap().unwrap();
        let long = Unread::Mistyped(Mistyped::LongChain);
        assert_eq!(walk.notes(n(1), 8, &seat), Err(long));
        assert_eq!(walk.mode(n(1), &seat.place), Err(long));
        assert_eq!(walk.rate(n(1), &seat.place), Err(long));
        assert_eq!(walk.stood_in(n(1), &seat.place.scope), Err(long));
        // Starting one link in leaves `MAX_CHAIN` links, which is read to its end.
        assert_eq!(walk.stood_in(n(2), &seat.place.scope), Ok(n(end)));
    }

    #[test]
    fn a_chain_that_follows_its_own_curve_or_swings_does_not_take_the_songs() {
        let degrees = curve(ValueUnit::Degrees, ValueMode::Hold, 4, &[(0, 2.0)]);
        let off = Body::Apply {
            transform: Transform::Swing { amount: 0.25 },
            bypassed: true,
            main: n(1),
            sides: Vec::new(),
        };
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, degrees),
            (3, stage(Transform::Follow, 1, &[2])),
            (4, stage(Transform::Swing { amount: 0.25 }, 1, &[])),
            (5, off),
            (6, stage(Transform::Stack, 5, &[3])),
        ];
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let place = walk.alone().place;
        let mut taken = |node| {
            let taken = walk.takes(n(node), &place.scope);
            (taken.harmony, taken.feel)
        };
        assert_eq!(taken(1), (true, true));
        assert_eq!(taken(3), (false, true));
        assert_eq!(taken(4), (true, false));
        assert_eq!(taken(5), (true, true));
        assert_eq!(taken(6), (false, true));
    }

    #[test]
    fn a_seat_has_one_before_it_until_the_song_or_the_item_begins() {
        let project = song([(1, notes(1, &[(0, degree(1))]))]);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let alone = walk.alone();
        assert_eq!(walk.before(n(1), &alone, 5), Ok(Some(alone)));
        let first = walk.seat(Whose::Song, 0).unwrap().unwrap().rooted(0);
        let second = walk.seat(Whose::Song, 1).unwrap().unwrap().rooted(1);
        assert_eq!(walk.before(n(1), &first, 0), Ok(None));
        assert_eq!(walk.before(n(1), &second, 1), Ok(Some(first)));
    }

    #[test]
    fn a_step_back_is_read_where_it_lies_on_the_song_however_the_node_is_stretched() {
        let project = song([(1, notes(1, &[(0, degree(1))]))]);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let song_step = |seat: Option<Seat>| seat.and_then(|seat| seat.place.song_step);
        let nine = walk.seat(Whose::Song, 9).unwrap().unwrap().rooted(9);
        // Step 9 of a node read at song step 9, played at half speed: its input's step 4
        // lies at song step 8, and the step before that at song step 6.
        let slow = nine.stretched(1, 2);
        assert_eq!(walk.back(n(1), &slow, 4, 1).map(song_step), Ok(Some(6)));
        assert_eq!(walk.back(n(1), &slow, 4, 5), Ok(None));
        // Sixteen times as fast, the sixteen steps before lie in the one song step.
        let fast = nine.stretched(16, 1);
        let steps: Vec<_> = (1..=16)
            .map(|back| walk.back(n(1), &fast, 16 * 9 + 15, back).map(song_step))
            .collect();
        let expected = [Ok(Some(9)); 15].into_iter().chain([Ok(Some(8))]);
        assert_eq!(steps, expected.collect::<Vec<_>>());
        // Read three steps later, as a shift reads its input, the input's step 12 lies
        // at song step 9 and the step before it at song step 8. Read four steps
        // earlier, as a join reads the input it has come to, its step 5 lies at song
        // step 9 and the step before it at song step 8.
        let later = nine.moved(3);
        assert_eq!(walk.back(n(1), &later, 12, 1).map(song_step), Ok(Some(8)));
        let earlier = nine.moved(-4);
        assert_eq!(walk.back(n(1), &earlier, 5, 1).map(song_step), Ok(Some(8)));
        // Twice as fast from the song's first step, the step before the input's first
        // lies half a step before the song.
        let first = walk.seat(Whose::Song, 0).unwrap().unwrap().rooted(0);
        assert_eq!(walk.back(n(1), &first.stretched(2, 1), 0, 1), Ok(None));
        // Played backwards so that step `k` of the input starts song step `11 - k`, the
        // step before step 2 starts song step 10.
        let reversed = nine.reversed(Some(11));
        assert_eq!(
            walk.back(n(1), &reversed, 2, 1).map(song_step),
            Ok(Some(10))
        );
        // Slowed twice by 2^31, a step of the input is 2^62 song steps long, which a
        // clock counts: the step before the first is before the song. Slowed past what
        // a clock counts, the step itself is read where it is, and a step before it is
        // refused rather than guessed.
        let slowest = nine.stretched(1, 1 << 31).stretched(1, 1 << 31);
        assert_eq!(walk.back(n(1), &slowest, 0, 1), Ok(None));
        let past = slowest.stretched(1, 2);
        assert_eq!(walk.back(n(1), &past, 0, 1), Err(Unread::Unplaced(n(1))));
        let mut unplaced = nine;
        for _ in 0..5 {
            unplaced = unplaced.stretched(1, u32::MAX);
        }
        assert_eq!(walk.back(n(1), &unplaced, 0, 0), Ok(Some(unplaced)));
        assert_eq!(
            walk.back(n(1), &unplaced, 0, 1),
            Err(Unread::Unplaced(n(1)))
        );
    }

    #[test]
    fn a_node_read_at_two_steps_in_one_reading_gives_each_step_its_own() {
        // A rhythm stacked on itself a step late.
        let nodes = [
            (1, rhythm("x...")),
            (2, stage(Transform::Shift { steps: 1 }, 1, &[])),
            (3, stage(Transform::Stack, 1, &[2])),
        ];
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let mut struck = |step| walk.hits(n(3), step, &seat).unwrap().len();
        assert_eq!([struck(0), struck(1), struck(2)], [1, 1, 0]);
        // At its second step the stack reads the rhythm twice: there, where it rests,
        // and a step earlier, where it is struck.
        let (_, trail) = walk.traced(|walk| walk.hits(n(3), 1, &seat));
        let rhythm = trail.iter().filter(|read| read.node == n(1));
        let read: Vec<_> = rhythm.map(|read| (read.when, &read.yielded)).collect();
        let (rest, hit) = (Seen::Hits(Vec::new()), Seen::Hits(vec![Hit::ON_THE_STEP]));
        assert_eq!(read, [(1.0, &Ok(rest)), (0.0, &Ok(hit))]);
    }

    #[test]
    fn notes_remembered_at_one_step_are_not_given_for_another() {
        // Notes stacked on themselves a step late.
        let nodes = [
            (1, notes(4, &[(0, degree(1))])),
            (2, stage(Transform::Shift { steps: 1 }, 1, &[])),
            (3, stage(Transform::Stack, 1, &[2])),
        ];
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let mut sounded = |step| {
            let read = walk.notes(n(3), step, &seat).unwrap();
            let pitch = |note: &Sounding<'_>| note.sounded().lead().pitch.get();
            read.iter().map(pitch).collect::<Vec<_>>()
        };
        // Its second step reads the written notes at their second step, where there
        // are none, and at their first. Both are remembered, each for its own step.
        assert_eq!(sounded(1), [60]);
        assert_eq!(sounded(0), [60]);
        assert_eq!(sounded(2), [] as [u8; 0]);
        let (_, trail) = walk.traced(|walk| {
            walk.notes(n(3), 1, &seat).unwrap();
            walk.notes(n(1), 1, &seat).unwrap().len()
        });
        let written = trail.iter().filter(|read| read.node == n(1));
        let read: Vec<_> = written.map(|read| (read.when, read.recalled)).collect();
        assert_eq!(read, [(1.0, false), (0.0, false), (1.0, true)]);
    }

    #[test]
    fn a_mask_gated_by_the_notes_it_reads_two_steps_back_reads_each_at_its_own_step() {
        let nodes = [
            (1, notes(4, &[(0, degree(1)), (2, degree(3))])),
            (2, stage(Transform::Shift { steps: 2 }, 1, &[])),
            (3, stage(Transform::Mask, 2, &[1])),
        ];
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        // The gate is the note written at the first step, and what passes is the note
        // written at the third, read two steps before the first.
        let (read, trail) = walk.traced(|walk| walk.notes(n(3), 0, &seat));
        let pitches = read.unwrap();
        let pitches: Vec<_> = pitches.iter().map(|note| note.tones.lead().pitch).collect();
        assert_eq!(pitches, [Pitch::degree(3)]);
        let read = trail.iter().map(|read| {
            let by = read.by.map(|by| trail[by].node.get());
            (read.node.get(), by, read.when)
        });
        let expected = [
            (3, None, 0.0),
            (1, Some(3), 0.0),
            (2, Some(3), 0.0),
            (1, Some(2), -2.0),
        ];
        assert_eq!(read.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn a_node_read_for_itself_is_not_moved_by_the_songs_harmony() {
        // The song's harmony is three degrees up from its seventeenth step.
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, degrees(32, &[(0, 0.0), (16, 3.0)])),
        ];
        let followed = Edit::Song(Song::Harmony(Some(n(2))));
        let project = song(nodes).edited([followed]).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let mut written = |whose| {
            let seat = walk.seat(whose, 16).unwrap().unwrap();
            let read = walk.notes(n(1), 16, &seat).unwrap();
            (seat.place.harmony, read[0].tones.lead().pitch)
        };
        assert_eq!(written(Whose::Alone), (0, Pitch::degree(1)));
        // Launched over the song at that step, the same node follows it.
        let launched = Whose::Launch { node: n(1) };
        assert_eq!(written(launched), (3, Pitch::degree(4)));
    }

    #[test]
    fn a_node_read_for_itself_is_in_the_songs_key_where_an_instance_sets_another() {
        // A song in D minor, and from its seventeenth step a section in G major whose
        // harmony is four degrees up.
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, degrees(16, &[(0, 1.0)])),
            (3, degrees(16, &[(0, 4.0)])),
        ];
        let edits = [
            Edit::Song(Song::Key(key(62, Scale::MINOR))),
            Edit::Song(Song::Harmony(Some(n(2)))),
            section(1, 16),
            instance(1, 1, 16),
            in_section(1, Setting::Key(Some(key(67, Scale::MAJOR)))),
            in_section(1, Setting::Harmony(Some(n(3)))),
        ];
        let project = song(nodes).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let mut sounded = |whose| {
            let seat = walk.seat(whose, 16).unwrap().unwrap();
            let read = walk.notes(n(1), 16, &seat).unwrap();
            read[0].sounded().lead().pitch.get()
        };
        assert_eq!(sounded(Whose::Alone), 62);
        // Read where the song is, it is in the section's key; launched there, it
        // follows the section's harmony as well.
        let launched = Whose::Launch { node: n(1) };
        assert_eq!((sounded(Whose::Song), sounded(launched)), (67, 74));
    }
    fn moving(target: cadence_model::address::Address, by: u64) -> Edit {
        use cadence_model::modulation::{Edit as Modulate, Modulation};
        Edit::Modulations(Modulate::Add(Modulation {
            id: id!(ModulationId(1)),
            name: name!("Sway"),
            target: target.into(),
            node: n(by),
        }))
    }

    fn shift_steps(node: u64) -> cadence_model::address::Address {
        cadence_model::address::Address::Node {
            node: n(node),
            param: NodeParam::ShiftSteps,
        }
    }

    #[test]
    fn a_setting_moved_by_a_curve_that_reads_the_setting_is_refused() {
        // The shift's steps are moved by the shift itself.
        let nodes = [
            (
                1,
                curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.5)]),
            ),
            (2, stage(Transform::Shift { steps: 0 }, 1, &[])),
        ];
        let draft = unfinished(&song(nodes), [moving(shift_steps(2), 2)]);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(draft.parts(), &grooves);
        let seat = walk.song_seat(0);
        let circular = Err(Unread::Circular(shift_steps(2).into()));
        assert_eq!(walk.curve(n(2), 0.0, &seat), circular);
        let moment = crate::driven::Moment::Step(0);
        assert_eq!(walk.value(shift_steps(2), moment), circular.map(Some));
        // Read for itself, apart from the song, nothing moves it.
        let alone = walk.alone();
        assert_eq!(walk.curve(n(2), 0.0, &alone), Ok(0.5));
    }

    #[test]
    fn a_remembered_setting_does_not_hide_a_modulation_that_reads_what_it_moves() {
        // A join of a flat curve and a shift, read at twice its speed: at the start of
        // step 0 it reads the flat curve, and halfway through step 0 it reads the shift.
        // Reading the shift first remembers its setting at step 0, yet reading the
        // modulation or the macro dial halfway through step 0 still reads round to it.
        use cadence_model::macros::{Binding, Edit as Turn, Macro, MacroSlot};
        let flat = curve(ValueUnit::Normalized, ValueMode::Hold, 1, &[(0, 0.5)]);
        let nodes = [
            (1, flat),
            (2, stage(Transform::Shift { steps: 0 }, 1, &[])),
            (3, stage(Transform::Concat, 1, &[2])),
            (4, stage(Transform::TimeScale { num: 2, den: 1 }, 3, &[])),
        ];
        let half = crate::driven::Moment::Time(0.5);
        let grooves = GrooveBank::empty();

        let direct = unfinished(&song(nodes.clone()), [moving(shift_steps(2), 4)]);
        let circular = Err(Unread::Circular(shift_steps(2).into()));
        let mut cold = Walk::new(direct.parts(), &grooves);
        assert_eq!(cold.value(shift_steps(2), half), circular.map(Some));
        let mut warm = Walk::new(direct.parts(), &grooves);
        let seat = warm.song_seat(0);
        assert_eq!(warm.curve(n(2), 0.0, &seat), Ok(0.5));
        assert_eq!(warm.value(shift_steps(2), half), circular.map(Some));

        let slot = MacroSlot::new(1).unwrap();
        let dial = cadence_model::address::Address::Macro(slot);
        let binding = Binding::new(shift_steps(2).into(), 0.0, 1.0).unwrap();
        let edits = [
            Edit::Macros(Turn::Add {
                slot,
                held: Macro::new(name!("Turn")),
            }),
            Edit::Macros(Turn::Bind { slot, binding }),
            moving(dial, 4),
        ];
        let turned = unfinished(&song(nodes), edits);
        let circular = Err(Unread::Circular(dial.into()));
        let mut cold = Walk::new(turned.parts(), &grooves);
        assert_eq!(cold.value(dial, half), circular.map(Some));
        let mut warm = Walk::new(turned.parts(), &grooves);
        let seat = warm.song_seat(0);
        assert_eq!(warm.curve(n(2), 0.0, &seat), Ok(0.5));
        assert_eq!(warm.value(dial, half), circular.map(Some));
    }

    #[test]
    fn a_reading_through_settings_is_no_deeper_than_one_through_inputs() {
        // Each shift's steps follow the next shift, sixteen deep.
        use cadence_model::modulation::{Edit as Modulate, Modulation};
        let flat = curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.5)]);
        let mut nodes = vec![(1, flat)];
        let mut edits = Vec::new();
        for node in 2..=17 {
            nodes.push((node, stage(Transform::Shift { steps: 0 }, 1, &[])));
            edits.push(Edit::Modulations(Modulate::Add(Modulation {
                id: cadence_id::ModulationId::new(node).unwrap(),
                name: name!("Chain"),
                target: shift_steps(node).into(),
                node: n(node + 1),
            })));
        }
        nodes.push((18, stage(Transform::Shift { steps: 0 }, 1, &[])));
        let project = song(nodes).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let read = |node| {
            let mut walk = Walk::new(project.parts(), &grooves);
            let seat = walk.song_seat(0);
            walk.curve(n(node), 0.0, &seat)
        };
        assert_eq!(read(10), Ok(0.5));
        assert_eq!(read(2), Err(Unread::Mistyped(Mistyped::TooDeep)));
    }

    #[test]
    fn a_harmony_that_cannot_be_read_refuses_the_seats_that_follow_it() {
        // The harmony is shifted by a curve whose own shift moves itself.
        use cadence_model::modulation::{Edit as Modulate, Modulation};
        let flat = curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.5)]);
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, degrees(4, &[(0, 2.0)])),
            (3, stage(Transform::Shift { steps: 0 }, 2, &[])),
            (4, flat),
            (5, stage(Transform::Shift { steps: 0 }, 4, &[])),
        ];
        let modulation = |id, target: cadence_model::address::Address| {
            Edit::Modulations(Modulate::Add(Modulation {
                id,
                name: name!("Loop"),
                target: target.into(),
                node: n(5),
            }))
        };
        let edits = [
            Edit::Song(Song::Harmony(Some(n(3)))),
            modulation(id!(ModulationId(1)), shift_steps(3)),
            modulation(id!(ModulationId(2)), shift_steps(5)),
        ];
        let draft = unfinished(&song(nodes), edits);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(draft.parts(), &grooves);
        let circular = Unread::Circular(shift_steps(5).into());
        let launched = Whose::Launch { node: n(1) };
        assert_eq!(walk.seat(launched, 0), Err(circular));
        // The song's own seat follows no harmony.
        assert!(walk.seat(Whose::Song, 0).is_ok());
    }

    #[test]
    fn a_setting_is_worked_out_once_for_each_song_step() {
        // The notes shifted by a curve, stacked on themselves a step later.
        let nodes = [
            (1, notes(4, &[(0, degree(1))])),
            (
                2,
                curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.5)]),
            ),
            (3, stage(Transform::Shift { steps: 0 }, 1, &[])),
            (4, stage(Transform::Shift { steps: 1 }, 3, &[])),
            (5, stage(Transform::Stack, 3, &[4])),
        ];
        let project = song(nodes).edited([moving(shift_steps(3), 2)]).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.song_seat(0);
        // The shift is read at two of its steps, and the curve that moves its steps
        // once.
        let (read, trail) = walk.traced(|walk| walk.notes(n(5), 0, &seat));
        assert!(read.is_ok());
        let shifted = trail.iter().filter(|read| read.node == n(3)).count();
        let moving = trail.iter().filter(|read| read.node == n(2)).count();
        assert_eq!((shifted, moving), (2, 1));
        // What the stack costs counts the setting each time it is read, worked out
        // or not: it is what its two inputs cost read apart, its step and its notes.
        let (stacked, whole) = cost(&project, 5, 0);
        let (once, later) = (cost(&project, 3, 0), cost(&project, 4, 0));
        assert_eq!((stacked, once.0, later.0), (Ok(1), Ok(1), Ok(0)));
        assert_eq!(whole, 1 + once.1 + later.1 + 1);
    }

    #[test]
    fn hits_read_twice_at_one_step_are_read_once() {
        let nodes = [(1, rhythm("x...")), (2, stage(Transform::Stack, 1, &[1]))];
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let (read, trail) = walk.traced(|walk| walk.hits(n(2), 0, &seat));
        assert_eq!(read.map(|hits| hits.len()), Ok(2));
        let rhythm = trail.iter().filter(|read| read.node == n(1));
        let recalled: Vec<bool> = rhythm.map(|read| read.recalled).collect();
        assert_eq!(recalled, [false, true]);
    }

    #[test]
    fn a_node_that_strikes_more_than_a_step_holds_is_refused() {
        // Each stack plays the one before it twice: the tenth strikes 512 notes.
        let mut nodes = vec![(1, notes(1, &[(0, degree(1))]))];
        for node in 2..=10 {
            nodes.push((node, stage(Transform::Stack, node - 1, &[node - 1])));
        }
        // Sixteen steps of the sixth, 32 notes each, in one.
        nodes.push((11, stage(Transform::TimeScale { num: 16, den: 1 }, 6, &[])));
        // A stack that is past the most before it comes to its last input.
        nodes.push((12, notes(1, &[(0, degree(3))])));
        nodes.push((13, stage(Transform::Stack, 9, &[9, 12])));
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let struck = walk.notes(n(9), 0, &seat).map(|notes| notes.len());
        assert_eq!(struck, Ok(256));
        assert_eq!(walk.notes(n(10), 0, &seat), Err(Unread::Crowded(n(10))));
        assert_eq!(walk.hits(n(10), 0, &seat), Err(Unread::Crowded(n(10))));
        assert_eq!(walk.notes(n(11), 0, &seat), Err(Unread::Crowded(n(11))));
        let (read, trail) = walk.traced(|walk| walk.notes(n(13), 0, &seat));
        assert_eq!(read, Err(Unread::Crowded(n(13))));
        assert!(trail.iter().all(|read| read.node != n(12)));
    }

    /// What reading the notes of `node` at song step `step` yields and costs, under a
    /// limit of `most`, with a walk that has read nothing before.
    fn cost_under(
        project: &Project,
        node: u64,
        step: u64,
        most: u64,
    ) -> (Result<usize, Unread>, u64) {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        walk.most_work = most;
        let seat = walk.song_seat(step);
        let (read, cost) = walk.costed(|walk| walk.notes(n(node), step as i64, &seat));
        (read.map(|notes| notes.len()), cost)
    }

    /// What reading the notes of `node` at song step `step` yields and costs.
    fn cost(project: &Project, node: u64, step: u64) -> (Result<usize, Unread>, u64) {
        cost_under(project, node, step, MOST_WORK)
    }

    /// How many steps of each node reading `node` at song step `step` reads: a step for
    /// each time one is read, remembered or not.
    fn steps_read(project: &Project, node: u64, step: u64) -> HashMap<NodeId, u64> {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.song_seat(step);
        let (_, trail) = walk.traced(|walk| walk.notes(n(node), step as i64, &seat));
        let mut steps = HashMap::new();
        for read in &trail {
            *steps.entry(read.node).or_default() += 1;
        }
        steps
    }

    /// One note at the start of the longest a node is.
    fn sparse() -> Body {
        notes(1024, &[(0, degree(1))])
    }

    fn stretch(num: u16, den: u16) -> Transform {
        Transform::TimeScale { num, den }
    }

    #[test]
    fn a_step_costs_one_and_one_for_each_note_it_yields_besides_what_it_reads() {
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, stage(Transform::Stack, 1, &[1])),
            (3, notes(4, &[])),
            (4, sparse()),
            (5, stage(stretch(16, 1), 4, &[])),
            (
                6,
                curve(ValueUnit::Normalized, ValueMode::Ramp, 4, &[(0, 0.0)]),
            ),
            (7, stage(stretch(16, 1), 6, &[])),
            (8, stage(stretch(16, 1), 7, &[])),
        ];
        let project = song(nodes);
        assert_eq!(cost(&project, 1, 0), (Ok(1), 2));
        // The stack, each of its two readings of the notes, and its two notes. The
        // second reading is remembered, and costs what reading it again would.
        assert_eq!(cost(&project, 2, 0), (Ok(2), 1 + 2 + 2 + 2));
        assert_eq!(cost(&project, 3, 0), (Ok(0), 1));
        // Sixteen steps of the sparse notes, one of them with its note.
        assert_eq!(cost(&project, 5, 0), (Ok(1), 1 + 16 + 1 + 1));
        // A curve read at a point: one for each node on its path.
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.song_seat(0);
        let read = walk.costed(|walk| walk.curve(n(8), 0.5, &seat));
        assert_eq!(read, (Ok(0.0), 3));
    }

    #[test]
    fn a_reading_past_the_limit_is_refused_naming_the_node_read_where_its_count_passed() {
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, stage(Transform::Stack, 1, &[1])),
        ];
        let project = song(nodes);
        let refused = |node| Err(Unread::TooCostly(n(node)));
        assert_eq!(cost_under(&project, 2, 0, 7), (Ok(2), 7));
        // The stack's own notes pass six.
        assert_eq!(cost_under(&project, 2, 0, 6).0, refused(2));
        // The second reading of the notes, remembered, would pass four: it is read
        // again, and passes where its note is counted.
        assert_eq!(cost_under(&project, 2, 0, 4).0, refused(1));
        assert_eq!(cost_under(&project, 2, 0, 0).0, refused(2));
    }

    #[test]
    fn what_a_reading_costs_is_the_same_whatever_was_read_and_remembered_before_it() {
        use crate::fixture::held_for;
        use cadence_model::material::transform::ArpMode;
        let arp = Transform::Arp {
            mode: ArpMode::Up,
            rate: 3,
        };
        let held: Vec<_> = (0..4)
            .map(|step| (step, held_for(step as i16 + 1, 2.5)))
            .collect();
        let nodes = [
            (1, notes(4, &held)),
            (2, stage(Transform::Stack, 1, &[1])),
            (3, stage(arp, 2, &[])),
            (4, stage(stretch(11, 3), 3, &[])),
            (5, stage(Transform::Swing { amount: 0.25 }, 4, &[])),
            (6, stage(Transform::Reverse, 5, &[])),
            (7, stage(Transform::Stack, 6, &[3, 5])),
        ];
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        for step in 0..8 {
            let (cold, cost) = cost(&project, 7, step);
            assert!(cold.is_ok() && cost > 100, "{step}: {cost}");
            let at = |walk: &mut Walk<'_>, step: u64| {
                let seat = walk.song_seat(step);
                let (read, cost) = walk.costed(|walk| walk.notes(n(7), step as i64, &seat));
                (read.map(|notes| notes.len()), cost)
            };
            let mut warm = Walk::new(project.parts(), &grooves);
            for near in [step.saturating_sub(1), step + 1, step] {
                let _ = at(&mut warm, near);
            }
            let mut forgotten = Walk::new(project.parts(), &grooves);
            let _ = at(&mut forgotten, step);
            forgotten.forget();
            let short = cost_under(&project, 7, step, cost - 1).0;
            assert!(short.is_err());
            for walk in [&mut warm, &mut forgotten] {
                walk.most_work = MOST_WORK;
                assert_eq!(at(walk, step), (cold, cost));
                // Under smaller limits, sixteen or so of them, it is refused where it
                // is read cold.
                for most in (0..cost).step_by(cost as usize / 16 + 1) {
                    walk.most_work = most;
                    let refused = cost_under(&project, 7, step, most).0;
                    assert_eq!(at(walk, step).0, refused, "{step}, {most}");
                }
            }
        }
    }

    #[test]
    fn a_stretch_reads_each_step_of_its_input_a_step_of_its_own_reaches_into() {
        // Eleven steps in three: the first step reads four, and one that begins a
        // third of the way into a step reads five.
        let nodes = [
            (1, sparse()),
            (2, stage(stretch(11, 3), 1, &[])),
            (3, stage(stretch(1, 3), 1, &[])),
        ];
        let project = song(nodes);
        assert_eq!(cost(&project, 2, 0), (Ok(1), 1 + 4 + 1 + 1));
        assert_eq!(cost(&project, 2, 1), (Ok(0), 1 + 5));
        assert_eq!(cost(&project, 2, 2), (Ok(0), 1 + 4));
        // A third as fast, each step reads the one step it is within.
        assert_eq!(
            steps_read(&project, 3, 4),
            HashMap::from([(n(3), 1), (n(1), 1)])
        );
    }

    #[test]
    fn a_slow_stretch_outside_fast_ones_reads_what_they_come_to() {
        let nodes = [
            (1, sparse()),
            (2, stage(stretch(2, 1), 1, &[])),
            (3, stage(stretch(16, 1), 2, &[])),
            (4, stage(stretch(16, 1), 3, &[])),
            (5, stage(stretch(16, 1), 4, &[])),
            (6, stage(stretch(1, 16), 5, &[])),
        ];
        let project = song(nodes);
        // The four come to 8192 steps of the notes, eight of them with a note.
        assert_eq!(cost(&project, 5, 0), (Ok(8), 1 + 8192 + 8 + 8));
        // The five come to 512 steps of the notes for one, and the stretches between
        // are not read.
        assert_eq!(cost(&project, 6, 0), (Ok(1), 1 + 512 + 1 + 1));
        let steps = steps_read(&project, 6, 0);
        assert_eq!(steps, HashMap::from([(n(6), 1), (n(1), 512)]));
    }

    #[test]
    fn a_chain_of_stages_that_each_read_two_steps_costs_twice_the_one_before() {
        // A reversal and a ratchet read two steps of their input for one. Over a node
        // that strikes nothing, a chain of `k` costs `2^(k + 1) - 1`: fifteen are
        // read, and sixteen are refused where the second step of the fifteenth begins,
        // past the 65536 the first came to.
        let twice = [Transform::Reverse, Transform::Ratchet { count: 2 }];
        for stage_of in twice {
            let mut nodes = vec![(1, notes(1024, &[]))];
            for node in 2..=17 {
                nodes.push((node, stage(stage_of.clone(), node - 1, &[])));
            }
            let project = song(nodes);
            for chain in 0..=15 {
                let read = cost(&project, chain + 1, 101);
                assert_eq!(read, (Ok(0), (2 << chain) - 1), "{stage_of:?} {chain}");
            }
            assert_eq!(cost(&project, 17, 101).0, Err(Unread::TooCostly(n(16))));
        }
    }

    #[test]
    fn a_step_read_on_two_clocks_is_remembered_for_each() {
        use cadence_model::material::transform::ArpMode;
        let arp = Transform::Arp {
            mode: ArpMode::Up,
            rate: 1,
        };
        // A note at the last step, held over the first.
        let nodes = [
            (1, notes(4, &[(3, crate::fixture::held_for(1, 4.0))])),
            (2, stage(arp, 1, &[])),
        ];
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.song_seat(0).rooted(0);
        // At the song's first step, nothing was struck before it.
        let forwards: Vec<Sounding> = walk.read(n(2), 0, &seat, 1).unwrap();
        assert!(forwards.is_empty());
        // Played backwards, the step before lies later in the song, and its note is
        // still held.
        let backwards: Vec<Sounding> = walk.read(n(2), 0, &seat.reversed(Some(6)), 1).unwrap();
        assert_eq!(backwards.len(), 1);
    }

    #[test]
    fn a_step_read_at_two_places_of_the_song_is_remembered_for_each() {
        use cadence_model::address::Address;
        use cadence_model::material::transform::NodeParam;
        use cadence_model::modulation::{Edit as Modulate, Modulation};
        // A transposition a modulation lifts an octave from song step 4.
        let lift = NodeParam::Transpose.spec().normalize(12.0);
        let rest = NodeParam::Transpose.spec().normalize(0.0);
        let rising = curve(
            ValueUnit::Normalized,
            ValueMode::Hold,
            16,
            &[(0, rest), (4, lift)],
        );
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, stage(Transform::Transpose { semitones: 0 }, 1, &[])),
            (3, rising),
            (4, notes(1, &[(0, degree(5))])),
        ];
        let modulation = Modulation {
            id: id!(ModulationId(1)),
            name: name!("Rise"),
            target: Address::Node {
                node: n(2),
                param: NodeParam::Transpose,
            }
            .into(),
            node: n(3),
        };
        let stand_in = Setting::StandIn {
            node: n(1),
            stand_in: Some(n(4)),
        };
        let edits = [
            Edit::Modulations(Modulate::Add(modulation)),
            section(1, 4),
            instance(1, 1, 8),
            in_instance(1, stand_in),
        ];
        let project = song(nodes).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        // The same step of the same node at song steps either side of the lift, then
        // at one song step in the instance and apart from it. Each is read within a
        // reading whose clock is not known, so the song step tells them apart.
        let [before, after, in_instance] = [1, 5, 9].map(|step| walk.song_seat(step));
        let beside = Seat {
            place: Place {
                scope: project.parts().song_scope(),
                ..in_instance.place
            },
            ..in_instance
        };
        let mut pitches = Vec::new();
        for seat in [before, after, in_instance, beside] {
            let read: Vec<Sounding<'_>> = walk.read(n(2), 0, &seat, 1).unwrap();
            pitches.push(read[0].sounded().lead().pitch.get());
        }
        assert_eq!(pitches, [60, 72, 79, 72]);
    }

    #[test]
    fn an_arpeggio_reads_back_as_far_as_the_longest_gate_lasts_and_pays_for_each_step() {
        use cadence_model::material::transform::ArpMode;
        let arp = Transform::Arp {
            mode: ArpMode::Up,
            rate: 1,
        };
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, stage(arp.clone(), 1, &[])),
        ];
        let project = song(nodes);
        // Its own step, sixty-five steps of a node one step long, each with its note,
        // its one tick looking through the one tone held in its step, and the note it
        // plays.
        let longest = NoteGate::MAX.as_f32() as u64 + 1;
        assert_eq!(longest, 65);
        assert_eq!(cost(&project, 2, 100), (Ok(1), 1 + longest * 2 + 1 + 1));
        let steps = steps_read(&project, 2, 100);
        assert_eq!(steps, HashMap::from([(n(2), 1), (n(1), longest)]));
        // Nothing is before the song.
        assert_eq!(cost(&project, 2, 10), (Ok(1), 1 + 11 * 2 + 1 + 1));
        // At four ticks a step, each looks through the tone held, and the first three
        // find it held and play it.
        let faster = Transform::Arp {
            mode: ArpMode::Up,
            rate: 4,
        };
        let faster = crate::fixture::node(3, stage(faster, 1, &[]));
        let project = project.edited([faster]).unwrap();
        assert_eq!(cost(&project, 3, 10), (Ok(3), 1 + 11 * 2 + 4 + 3));
        // A tone let go where the step begins, struck two thirds into the step before
        // and held a third, is not looked through at its tick: only the one struck two
        // thirds into this step is, which is not held there.
        let thirds = crate::fixture::at(crate::fixture::held_for(1, 1.0 / 3.0), 2.0 / 3.0);
        let nodes = [(1, notes(1, &[(0, thirds)])), (2, stage(arp, 1, &[]))];
        assert_eq!(cost(&song(nodes), 2, 100), (Ok(0), 1 + longest * 2 + 1));
    }

    #[test]
    fn a_reading_near_the_deepest_is_refused_only_where_it_reads_what_is_too_deep() {
        // A join plays a shallow input, then one two shifts deep. A reversal of it and
        // a stretch of it are read three readings short of the deepest: where they
        // play the shallow input they are read, and where the deep one, refused. How
        // the join moves and how fast it is read are its own, however deep the
        // reading that asks.
        let flat = curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.5)]);
        let struck = notes(4, &[(0, degree(1))]);
        let deep = |first, input: u64| {
            let shift = |by| stage(Transform::Shift { steps: 0 }, by, &[]);
            [(first, shift(input)), (first + 1, shift(first))]
        };
        let join = |main, deep| stage(Transform::Concat, main, &[deep]);
        let mut nodes = vec![(1, flat), (2, struck)];
        nodes.extend(deep(3, 1));
        nodes.extend(deep(5, 2));
        nodes.push((7, join(1, 4)));
        nodes.push((8, stage(Transform::Reverse, 7, &[])));
        nodes.push((9, join(2, 6)));
        nodes.push((10, stage(Transform::TimeScale { num: 2, den: 1 }, 9, &[])));
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let near = MAX_DEPTH - 3;
        let curve_at = |time| {
            let mut walk = Walk::new(project.parts(), &grooves);
            let seat = walk.song_seat(0);
            walk.read::<f32>(n(8), time, &seat, near)
        };
        let notes_at = |step| {
            let mut walk = Walk::new(project.parts(), &grooves);
            let seat = walk.song_seat(0);
            let read = walk.read::<Vec<Sounding<'_>>>(n(10), step, &seat, near);
            read.map(|struck| struck.len())
        };
        let too_deep = Err(Unread::Mistyped(Mistyped::TooDeep));
        assert_eq!(curve_at(7.0), Ok(0.5));
        assert_eq!(curve_at(0.0), too_deep);
        assert_eq!(notes_at(0), Ok(1));
        assert_eq!(notes_at(2), too_deep.map(|_: f32| 0));
    }

    #[test]
    fn a_draft_whose_stages_read_each_other_round_is_read_as_too_deep() {
        // Stretches 2 and 3 read each other, and an item plays 2 over the song.
        let unstretched = Transform::TimeScale { num: 1, den: 1 };
        let edits = [
            node(2, stage(unstretched.clone(), 3, &[])),
            node(3, stage(unstretched, 2, &[])),
            item(1, Play::of(n(2)), 0, 4),
        ];
        let draft = unfinished(&band([]), edits);
        let grooves = GrooveBank::empty();
        let too_deep = Unread::Mistyped(Mistyped::TooDeep);
        let mut walk = Walk::new(draft.parts(), &grooves);
        let place = walk.alone().place;
        assert_eq!(walk.mode(n(2), &place), Err(too_deep));
        assert_eq!(walk.rate(n(2), &place), Err(too_deep));
        let through = walk.stretch_through(n(3), (1, 1), &place, 0);
        assert_eq!(through.map(|through| through.read), Err(too_deep));
        let unplayed = Unplayed {
            by: Player::Lane(LANE),
            step: 0,
            why: too_deep,
        };
        let song = walk.song(&LiveFlags::default()).map(|_| ());
        assert_eq!(song, Err(Uncompiled::Unplayed(unplayed)));
    }

    #[test]
    fn how_a_node_moves_and_how_fast_are_worked_out_as_deep_as_a_chain_may_be_and_no_deeper() {
        // A draft's chain of stretches over a ramp, one node longer than a project's
        // chains may be: node `k` reads `k - 1`, so the chain from it is `k` nodes.
        let ramp = curve(ValueUnit::Normalized, ValueMode::Ramp, 4, &[(0, 0.0)]);
        let unstretched = Transform::TimeScale { num: 1, den: 1 };
        let longest = MAX_DEPTH as u64;
        let edits = (2..=longest + 1).map(|id| node(id, stage(unstretched.clone(), id - 1, &[])));
        let draft = unfinished(&song([(1, ramp)]), edits);
        let grooves = GrooveBank::empty();
        let too_deep = Unread::Mistyped(Mistyped::TooDeep);
        let mut walk = Walk::new(draft.parts(), &grooves);
        let place = walk.alone().place;
        // What a node part way down was worked out as is not taken where working it out
        // again would go too deep.
        assert_eq!(walk.mode(n(longest / 2), &place), Ok(ValueMode::Ramp));
        assert_eq!(walk.mode(n(longest), &place), Ok(ValueMode::Ramp));
        assert_eq!(walk.mode(n(longest + 1), &place), Err(too_deep));
        assert_eq!(walk.rate(n(longest), &place), Ok(Some(Rate::UNITY)));
        assert_eq!(walk.rate(n(longest + 1), &place), Err(too_deep));
        let through = |main| walk.stretch_through(n(main), (1, 1), &place, 0);
        assert_eq!(through(longest).map(|through| through.read), Ok(n(1)));
        assert_eq!(
            through(longest + 1).map(|through| through.read),
            Err(too_deep)
        );
    }

    #[test]
    fn a_reading_goes_as_deep_as_the_deepest_a_chain_may_be_and_no_deeper() {
        let project = song([(1, notes(1, &[(0, degree(1))]))]);
        let grooves = GrooveBank::empty();
        let read = |depth| {
            let mut walk = Walk::new(project.parts(), &grooves);
            let seat = walk.song_seat(0);
            let read = walk.read::<Vec<Sounding<'_>>>(n(1), 0, &seat, depth);
            read.map(|struck| struck.len())
        };
        assert_eq!(read(MAX_DEPTH - 1), Ok(1));
        assert_eq!(read(MAX_DEPTH), Err(Unread::Mistyped(Mistyped::TooDeep)));
    }

    #[test]
    fn what_was_remembered_shallow_is_refused_deep_where_reading_it_there_would_be() {
        // A join plays a shallow input, then one two shifts deep; the stretch of it
        // reads both at its second step, the notes four readings below it.
        let struck = notes(4, &[(0, degree(1))]);
        let shift = |by| stage(Transform::Shift { steps: 0 }, by, &[]);
        let nodes = [
            (1, struck),
            (2, shift(1)),
            (3, shift(2)),
            (4, stage(Transform::Concat, 1, &[3])),
            (5, stage(Transform::TimeScale { num: 2, den: 1 }, 4, &[])),
        ];
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        fn read(walk: &mut Walk<'_>, depth: usize) -> Result<usize, Unread> {
            let seat = walk.song_seat(0);
            let read = walk.read::<Vec<Sounding<'_>>>(n(5), 2, &seat, depth);
            read.map(|struck| struck.len())
        }
        let mut remembering = Walk::new(project.parts(), &grooves);
        assert_eq!(read(&mut remembering, 1), Ok(1));
        let too_deep = Err(Unread::Mistyped(Mistyped::TooDeep));
        for depth in (1..MAX_DEPTH).rev() {
            let cold = read(&mut Walk::new(project.parts(), &grooves), depth);
            let read = read(&mut remembering, depth);
            let deepest = MAX_DEPTH - 5;
            let expected = if depth <= deepest { Ok(1) } else { too_deep };
            assert_eq!((read, cold), (expected, expected), "{depth}");
        }
    }

    #[test]
    fn a_nodes_mode_is_worked_out_once_in_a_place() {
        // Each join plays the one before it twice over.
        let ramp = curve(ValueUnit::Normalized, ValueMode::Ramp, 4, &[(0, 0.0)]);
        let mut nodes = vec![(1, ramp)];
        for node in 2..=24 {
            nodes.push((node, stage(Transform::Concat, node - 1, &[node - 1])));
        }
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let place = walk.alone().place;
        assert_eq!(walk.mode(n(24), &place), Ok(ValueMode::Ramp));
        assert_eq!(walk.modes.len(), 24);
    }
    #[test]
    fn a_nodes_mode_and_cost_are_its_own_in_each_instance() {
        // In the instance, a ramp stands in for the held curve, and three stretches
        // of sixteen for the notes.
        let held = curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.0)]);
        let ramp = curve(ValueUnit::Normalized, ValueMode::Ramp, 4, &[(0, 0.0)]);
        let nodes = [
            (1, held),
            (2, ramp),
            (3, stage(Transform::Concat, 1, &[1])),
            (4, sparse()),
            (5, sparse()),
            (6, stage(stretch(16, 1), 5, &[])),
            (7, stage(stretch(16, 1), 6, &[])),
            (8, stage(stretch(16, 1), 4, &[])),
            (9, stage(stretch(16, 1), 7, &[])),
        ];
        let stand_in = |node, stand_in| Setting::StandIn {
            node: n(node),
            stand_in: Some(n(stand_in)),
        };
        let edits = [
            section(1, 4),
            instance(1, 1, 8),
            in_instance(1, stand_in(1, 2)),
            in_instance(1, stand_in(4, 9)),
        ];
        let project = song(nodes).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let song_place = walk.seat(Whose::Song, 0).unwrap().unwrap().place;
        let in_instance = walk.seat(Whose::Song, 8).unwrap().unwrap().place;
        assert_eq!(walk.mode(n(3), &song_place), Ok(ValueMode::Hold));
        assert_eq!(walk.mode(n(3), &in_instance), Ok(ValueMode::Ramp));
        // Sixteen steps of the sparse notes in the song, and in the instance sixteen
        // of three stretches of sixteen, which read 65536 steps and pass the limit.
        assert_eq!(cost(&project, 8, 0), (Ok(1), 1 + 16 + 1 + 1));
        assert_eq!(cost(&project, 8, 8).0, Err(Unread::TooCostly(n(5))));
    }

    #[test]
    fn a_round_longer_than_a_stream_counts_is_refused_where_it_is_read() {
        // Lengths of 32 and of each odd prime to 47 come round together only after
        // more steps than an `i64` counts, and fewer than a `u64` does.
        let lengths = [32, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47];
        let mut nodes: Vec<_> = (1..)
            .zip(lengths)
            .map(|(node, length)| (node, notes(length, &[(0, degree(1))])))
            .collect();
        let sides: Vec<u64> = (2..=15).collect();
        nodes.push((16, stage(Transform::Stack, 1, &sides)));
        nodes.push((17, stage(Transform::Reverse, 16, &[])));
        nodes.push((18, stage(Transform::Concat, 1, &[16])));
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let place = seat.place;
        let period = walk.resolved(n(16), &place).map(|resolved| resolved.period);
        assert!(period.is_ok_and(|period| period > i64::MAX as u64));
        assert_eq!(walk.notes(n(16), 0, &seat).map(|notes| notes.len()), Ok(15));
        for stage in [17, 18] {
            assert_eq!(walk.notes(n(stage), 0, &seat), Err(Unread::TooLong(n(16))));
        }
    }
}
