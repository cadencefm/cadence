//! The one walk of the graph.
//!
//! Whatever a node yields — a curve, hits or notes — it is read by `Walk::read`: the
//! node that stands in for it is found, a stage switched off is passed through, and a
//! stage that only changes when its input is read sends the reading on at another time.
//! What differs from one yield to the next is on `Yield`: what a written node gives,
//! what a stretch and a reversal mean for it, and the stages only it has.

use crate::clock;
use crate::notes::Sounding;
use crate::stream::Hit;
use crate::trail::{Seen, Trail};
use cadence_id::{InstanceId, ItemId, NodeId, RackId};
use cadence_model::address::Target;
use cadence_model::arrangement::laid::{Laid, Lay};
use cadence_model::material::kind::Side;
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
///
/// With [`FASTEST`] it bounds what reading one step of a stream costs, whatever the
/// project. The step reads at most `FASTEST` steps of each node the stream is made
/// from, a step counted each time it is read, remembered or not; each of those gives at
/// most `MOST_STRUCK` notes or hits; and a stage that follows a curve reads it at one
/// point for each, along one path of at most [`MAX_DEPTH`] nodes. So one step of a
/// stream made from `n` nodes reads at most `n × FASTEST` steps of them and handles at
/// most `n × FASTEST × MOST_STRUCK` notes or hits, a little over a million for each
/// node, with at most `MAX_DEPTH` nodes of curve read for each. A setting is read once
/// for a node at a song step.
pub const MOST_STRUCK: usize = 256;

/// The most steps of any one node a stream may read for one step of its own, counting
/// a step each time it is read, along every way the stream reads it: a stage's main
/// input, the sides of a stack, a join and an alternation, the gate of a mask and of
/// notes made from values, the step before that a swing and a ratchet read, the steps
/// back an arpeggio looks for what is still held (as far as the longest gate lasts,
/// 65, and no further than its input takes to come round), the two steps a reversal
/// reads, and the steps a stretch reads ([`clock::most_steps`]). The count runs
/// from the stream inward, multiplying along each way and adding the ways together.
/// Stretches directly one inside another are read as the one stretch they come to, so
/// a slow stretch outside fast ones counts for what they come to together, and is not
/// refused for the fast ones alone.
///
/// It is three stretches of sixteen one inside another, or an arpeggio of anything up
/// to 63 times as fast. Read faster, one step would read a song's worth of what it is
/// made from. A stream read for where its clock is reads every input of every stage at
/// a point, and is held to the same count.
pub const FASTEST: u64 = 4096;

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
    /// One step of a node reads more than [`FASTEST`] steps of something it is made
    /// from.
    TooFast(NodeId),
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
pub struct Place<'a> {
    pub scope: Scope<'a>,
    /// Nothing when the node is read for itself, apart from the song.
    pub song_step: Option<u64>,
    /// How many degrees the harmony moves degree notes here.
    pub harmony: i32,
}

impl Place<'_> {
    fn instance(&self) -> Option<InstanceId> {
        self.scope.within().map(|placed| placed.instance.id)
    }
}

/// What the notes of a chain take from the song around them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken {
    /// The harmony: not taken by a chain with a stage that follows a curve of its own.
    pub harmony: bool,
    /// The feel: not taken by a chain with a stage that swings it already.
    pub feel: bool,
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
    pub fn place(&self) -> &Place<'a> {
        &self.place
    }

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Remembered {
    node: NodeId,
    step: i64,
    song_step: Option<u64>,
    instance: Option<InstanceId>,
    harmony: i32,
    reader: Reader,
    clock: Option<Clock>,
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

    /// What was read here before, when that is kept.
    fn recalled(_walk: &Walk<'a>, _key: (NodeId, Self::When), _seat: &Seat<'a>) -> Option<Self> {
        None
    }

    /// Keeps what was read here.
    fn kept(&self, _walk: &mut Walk<'a>, _key: (NodeId, Self::When), _seat: &Seat<'a>) {}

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

    /// Refuses a reading that would read too much for one of its own steps. Only a
    /// stream is read a step at a time.
    fn paced(_walk: &mut Walk<'a>, _id: NodeId, _place: &Place<'a>) -> Result<(), Unread> {
        Ok(())
    }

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
    pub id: NodeId,
    pub transform: &'a Transform,
    pub main: NodeId,
    pub sides: &'a [NodeId],
}

impl Stage<'_> {
    /// One of its side inputs, which a graph that holds together has.
    pub fn side(&self, index: usize) -> Result<NodeId, Unread> {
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
    modes: HashMap<(NodeId, Option<InstanceId>), ValueMode>,
    paces: HashMap<(NodeId, Option<InstanceId>, Reading), u64>,
    /// The control of a rack each control stage has been found to name, or that it
    /// names none.
    pub(crate) named: HashMap<(RackId, NodeId), Option<Control>>,
    pub(crate) notes: HashMap<Remembered, Vec<Sounding<'a>>>,
    pub(crate) hits: HashMap<Remembered, Vec<Hit>>,
    /// Each setting of a stage read at a song step, or apart from the song.
    pub(crate) settings: HashMap<(NodeId, NodeParam, Option<u64>), f32>,
    /// The targets whose place is being worked out, the outermost first.
    pub(crate) moving: Vec<Target>,
    /// Every reading of a node made, while they are being noted.
    pub(crate) trail: Option<Trail<'a>>,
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
            paces: HashMap::new(),
            named: HashMap::new(),
            notes: HashMap::new(),
            hits: HashMap::new(),
            settings: HashMap::new(),
            moving: Vec::new(),
            trail: None,
        }
    }

    pub fn parts(&self) -> Parts<'a> {
        self.parts
    }

    /// How many steps the song is.
    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// What every lane of the song plays once its sheets lie over one another.
    pub fn lay(&self) -> &Lay<'a> {
        &self.lay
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
            Whose::Launch { node } => (self.parts.scope_at(song_step), Some(node)),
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
    pub fn song_seat(&self, song_step: u64) -> Seat<'a> {
        Seat {
            whose: Whose::Song,
            place: Place {
                scope: self.parts.scope_at(song_step),
                song_step: Some(song_step),
                harmony: 0,
            },
            clock: None,
        }
    }

    /// What the notes a node sounds where a scope holds take from the song around them.
    /// Every stage the notes pass is asked, whichever input they come by, and a stage
    /// switched off does not count.
    pub fn takes(&mut self, node: NodeId, scope: &Scope<'a>) -> Taken {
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
    /// the same reader. The same seat for the step itself and apart from the song, and
    /// none before the song or before the reader's first step. However many ways a step
    /// is reached, it is read in the one seat.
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

    /// The body of the node read wherever `id` is named in a place, `depth` readings
    /// in.
    fn body_in(&self, id: NodeId, place: &Place<'a>, depth: usize) -> Result<&'a Body, Unread> {
        if depth >= MAX_DEPTH {
            return Err(Mistyped::TooDeep.into());
        }
        let read = self.stood_in(id, &place.scope)?;
        let node = self.parts.nodes.get(read).ok_or(Mistyped::Missing(read))?;
        Ok(node.body())
    }

    /// Whether a curve moves between its points in a place, or holds each until the
    /// next. A stage that changes time keeps what its input does, and one that plays
    /// several inputs moves if any of them does. It is the node's own, worked out from
    /// the node however deep the reading that asks.
    pub(crate) fn mode(&mut self, id: NodeId, place: &Place<'a>) -> Result<ValueMode, Unread> {
        self.mode_within(id, place, 0)
    }

    /// [`Walk::mode`], `depth` nodes into the node it is worked out for.
    fn mode_within(
        &mut self,
        id: NodeId,
        place: &Place<'a>,
        depth: usize,
    ) -> Result<ValueMode, Unread> {
        let key = (id, place.instance());
        if let Some(&mode) = self.modes.get(&key) {
            return Ok(mode);
        }
        let mode = match self.body_in(id, place, depth)? {
            Body::Values { mode, .. } => *mode,
            body @ Body::Apply { .. } => {
                let mut mode = ValueMode::Hold;
                for input in body.carried() {
                    if self.mode_within(input, place, depth + 1)? == ValueMode::Ramp {
                        mode = ValueMode::Ramp;
                    }
                }
                mode
            }
            _ => ValueMode::Hold,
        };
        self.modes.insert(key, mode);
        Ok(mode)
    }

    /// How many steps of what a node is made from pass in one of its own, in a place:
    /// the stretches along its main input, one after another. A stage switched off
    /// stretches nothing. Nothing when they come to more than a [`Rate`] holds.
    pub(crate) fn rate(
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
        let Some(rate) = self.rate(*main, place, depth + 1)? else {
            return Ok(None);
        };
        Ok(match transform {
            Transform::TimeScale { num: by, den: over } if !bypassed => rate.then(*by, *over),
            _ => Some(rate),
        })
    }

    /// The most steps of any one node a reading reads for one of its own steps, in a
    /// place: of every node the reading reaches, how many of its steps are read,
    /// counting a step each time it is read, along every way a node reads another
    /// ([`FASTEST`] lists them). Refused past `FASTEST`. It is the node's own, worked
    /// out from the node however deep the reading that asks.
    pub(crate) fn pace(
        &mut self,
        id: NodeId,
        place: &Place<'a>,
        reading: Reading,
    ) -> Result<u64, Unread> {
        let key = (id, place.instance(), reading);
        if let Some(&pace) = self.paces.get(&key) {
            return Ok(pace);
        }
        // Every node the reading reaches, each after every node that reads it.
        let mut inputs: HashMap<NodeId, Vec<Input>> = HashMap::new();
        let mut finished = Vec::new();
        self.reached(id, place, 0, reading, &mut inputs, &mut finished)?;
        let mut read: HashMap<NodeId, u64> = HashMap::from([(id, 1)]);
        let mut most = 1;
        for node in finished.iter().rev() {
            let steps = read.get(node).copied().unwrap_or_default();
            if steps > FASTEST {
                return Err(Unread::TooFast(id));
            }
            most = most.max(steps);
            for input in inputs.get(node).into_iter().flatten() {
                let each = read.entry(input.node).or_default();
                *each = each.saturating_add(steps.saturating_mul(input.steps));
            }
        }
        self.paces.insert(key, most);
        Ok(most)
    }

    /// Notes in `inputs` what one step of `id` reads, and what every node that reaches
    /// reads in turn, and adds each node to `finished` after every node it reads.
    fn reached(
        &mut self,
        id: NodeId,
        place: &Place<'a>,
        depth: usize,
        reading: Reading,
        inputs: &mut HashMap<NodeId, Vec<Input>>,
        finished: &mut Vec<NodeId>,
    ) -> Result<(), Unread> {
        if inputs.contains_key(&id) {
            return Ok(());
        }
        let read = match reading {
            Reading::Stream => self.reads(id, place, depth)?,
            Reading::Clock => self.reaches(id, place, depth)?,
        };
        inputs.insert(id, read.clone());
        for input in read {
            self.reached(input.node, place, input.depth, reading, inputs, finished)?;
        }
        finished.push(id);
        Ok(())
    }

    /// What a reading for the clock of a node `depth` nodes into it reads: every input
    /// of a stage at a point each, and the main input alone of one switched off.
    fn reaches(&self, id: NodeId, place: &Place<'a>, depth: usize) -> Result<Vec<Input>, Unread> {
        let input = |node| Input {
            node,
            steps: 1,
            depth: depth + 1,
        };
        Ok(match self.body_in(id, place, depth)? {
            Body::Apply {
                bypassed: true,
                main,
                ..
            } => vec![input(*main)],
            body => body.inputs().map(input).collect(),
        })
    }

    /// The streams one step of a node `depth` nodes into a reading reads, and how many
    /// steps of each at most. The curves a stage follows are read at a time for each
    /// note, not a step at a time.
    fn reads(&mut self, id: NodeId, place: &Place<'a>, depth: usize) -> Result<Vec<Input>, Unread> {
        let deeper = depth + 1;
        let input = |node, steps| Input {
            node,
            steps,
            depth: deeper,
        };
        let body = self.body_in(id, place, depth)?;
        let Body::Apply {
            transform,
            bypassed: false,
            main,
            sides,
        } = body
        else {
            // A stage switched off and a variation read a step of what they pass on.
            return Ok(body.carried().map(|node| input(node, 1)).collect());
        };
        let main = match transform {
            Transform::TimeScale { num, den } => {
                let through = self.stretch_through(*main, (*num, *den), place, deeper)?;
                Some(Input {
                    node: through.read,
                    steps: clock::most_steps(through.num, through.den),
                    depth: through.depth,
                })
            }
            Transform::Reverse | Transform::Swing { .. } | Transform::Ratchet { .. } => {
                Some(input(*main, 2))
            }
            Transform::Arp { .. } => Some(input(*main, self.reach(*main, place)?)),
            Transform::Shift { .. }
            | Transform::Every { .. }
            | Transform::Concat
            | Transform::Follow
            | Transform::Shape
            | Transform::Control { .. }
            | Transform::Transpose { .. }
            | Transform::Velocity { .. }
            | Transform::RangeFold { .. }
            | Transform::Chance { .. }
            | Transform::Mask
            | Transform::Stack => Some(input(*main, 1)),
            // What it reads of its main input is a curve.
            Transform::NotesFromValues { .. } => None,
        };
        let streams = matches!(transform.kind().sides().each, Side::Same | Side::Gate);
        let sides = sides.iter().filter(|_| streams).map(|&side| input(side, 1));
        Ok(main.into_iter().chain(sides).collect())
    }

    /// What a stretch of `by` whose input is `main`, `depth` nodes into a reading,
    /// reads: looking through every stretch directly inside it and every stage switched
    /// off on the way, the node it comes to and the one stretch they come to together,
    /// as far as that is counted in a stretch's terms.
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
        let song_step = seat.place.song_step;
        let recalled = self
            .moving
            .is_empty()
            .then(|| self.settings.get(&(id, param, song_step)).copied())
            .flatten();
        if let Some(value) = recalled {
            return Ok(value);
        }
        let address = cadence_model::address::Address::Node { node: id, param };
        let value = self.value_in(address, song_step.into(), depth)?;
        let value = value.unwrap_or(param.spec().default());
        self.settings.insert((id, param, song_step), value);
        Ok(value)
    }

    /// Reads a node. Every reading of every node is made here, which is what lets a
    /// trail of them be kept.
    pub(crate) fn read<Y: Yield<'a>>(
        &mut self,
        id: NodeId,
        when: Y::When,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Y, Unread> {
        if depth >= MAX_DEPTH {
            return Err(Mistyped::TooDeep.into());
        }
        let asked = id;
        let id = self.stood_in(id, &seat.place.scope)?;
        let rooted;
        let seat = match depth {
            // A reading begins here: the node read lies a step for a step on the song.
            0 => {
                Y::paced(self, id, &seat.place)?;
                rooted = seat.rooted(Y::step(when));
                &rooted
            }
            _ => seat,
        };
        let noted = self.trail.as_mut();
        let noted = noted.map(|trail| trail.begin(asked, id, Y::time(when)));
        let recalled = Y::recalled(self, (id, when), seat);
        let again = recalled.is_some();
        let read = match recalled {
            Some(read) => Ok(read),
            None => self.made(id, when, seat, depth),
        };
        let read = read.and_then(|read| match read.crowded() {
            true => Err(Unread::Crowded(id)),
            false => Ok(read),
        });
        if let (Some(trail), Some(noted)) = (self.trail.as_mut(), noted) {
            trail.end(noted, read.as_ref().map(Y::seen).map_err(|why| *why), again);
        }
        read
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
        let read = read.ordered();
        read.kept(self, (id, when), seat);
        Ok(read)
    }
}

/// What is read of a node a step at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Reading {
    /// What it strikes.
    Stream,
    /// Where its clock is, and the clock of everything it is made from.
    Clock,
}

/// A stream one step of a node reads.
#[derive(Clone, Copy, Debug)]
struct Input {
    node: NodeId,
    /// How many of its steps, at most.
    steps: u64,
    /// How many nodes into the reading it is.
    depth: usize,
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

/// The key a stream read at a step in a seat is remembered under.
pub(crate) fn remembered(node: NodeId, step: i64, seat: &Seat<'_>) -> Remembered {
    let place = &seat.place;
    Remembered {
        node,
        step,
        song_step: place.song_step,
        instance: place.instance(),
        harmony: place.harmony,
        reader: seat.whose.reader(),
        clock: seat.clock,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{
        curve, degree, degrees, in_instance, in_section, instance, key, n, notes, rhythm, section,
        song, stage, unfinished,
    };
    use crate::stream::Hit;
    use cadence_id::id;
    use cadence_model::arrangement::section::Setting;
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::project::{Edit, Project};
    use cadence_model::song::Edit as Song;
    use cadence_music::curve::ValueMode;
    use cadence_music::note::NoteGate;
    use cadence_music::pitch::Pitch;
    use cadence_music::scale::Scale;
    use cadence_notation::name;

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
        // Played backwards so that step `k` of the input starts song step `11 - k`, the
        // step before step 2 starts song step 10.
        let reversed = nine.reversed(Some(11));
        assert_eq!(
            walk.back(n(1), &reversed, 2, 1).map(song_step),
            Ok(Some(10))
        );
        // Slowed past what a clock counts, the step itself is read where it is, and a
        // step before it is refused rather than guessed.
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
        assert_eq!(struck, Ok(MOST_STRUCK));
        assert_eq!(walk.notes(n(10), 0, &seat), Err(Unread::Crowded(n(10))));
        assert_eq!(walk.hits(n(10), 0, &seat), Err(Unread::Crowded(n(10))));
        assert_eq!(walk.notes(n(11), 0, &seat), Err(Unread::Crowded(n(11))));
        let (read, trail) = walk.traced(|walk| walk.notes(n(13), 0, &seat));
        assert_eq!(read, Err(Unread::Crowded(n(13))));
        assert!(trail.iter().all(|read| read.node != n(12)));
    }

    /// What reading `node` at song step `step` strikes, and how many steps of each node
    /// it read: a step for each time one was read, remembered or not.
    fn work(
        project: &Project,
        node: u64,
        step: u64,
    ) -> (Result<usize, Unread>, HashMap<NodeId, u64>) {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.song_seat(step);
        let (read, trail) = walk.traced(|walk| walk.notes(n(node), step as i64, &seat));
        let mut steps = HashMap::new();
        for read in &trail {
            *steps.entry(read.node).or_default() += 1;
        }
        (read.map(|notes| notes.len()), steps)
    }

    /// A reading refused before it reads anything.
    fn refused(node: u64) -> (Result<usize, Unread>, HashMap<NodeId, u64>) {
        (Err(Unread::TooFast(n(node))), HashMap::new())
    }

    /// The most steps of any one node a reading read.
    fn most(steps: &HashMap<NodeId, u64>) -> u64 {
        steps.values().copied().max().unwrap_or_default()
    }

    /// One note at the start of the longest a node is: read as fast as the fastest, a
    /// step of it strikes four.
    fn sparse() -> Body {
        notes(1024, &[(0, degree(1))])
    }

    fn stretch(num: u16, den: u16) -> Transform {
        Transform::TimeScale { num, den }
    }

    #[test]
    fn a_stretch_reads_no_faster_than_the_fastest_and_a_curve_is_read_at_a_point() {
        let nodes = [
            (1, sparse()),
            (2, stage(stretch(16, 1), 1, &[])),
            (3, stage(stretch(16, 1), 2, &[])),
            (4, stage(stretch(16, 1), 3, &[])),
            (5, stage(stretch(2, 1), 4, &[])),
            (
                6,
                curve(ValueUnit::Normalized, ValueMode::Ramp, 4, &[(0, 0.0)]),
            ),
            (7, stage(stretch(16, 1), 6, &[])),
            (8, stage(stretch(16, 1), 7, &[])),
            (9, stage(stretch(16, 1), 8, &[])),
            (10, stage(stretch(16, 1), 9, &[])),
        ];
        let project = song(nodes);
        let (read, steps) = work(&project, 4, 0);
        assert_eq!((read, steps[&n(1)]), (Ok(4), FASTEST));
        assert_eq!(work(&project, 5, 0), refused(5));
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.song_seat(0);
        assert_eq!(walk.read::<f32>(n(10), 0.5, &seat, 0), Ok(0.0));
    }

    #[test]
    fn a_stretch_that_does_not_divide_evenly_counts_a_step_more_where_it_may_begin_partway() {
        // Eleven steps in three: a step that begins a third of the way into one reads
        // five. Ten in three read four at most.
        let mut nodes = vec![
            (1, sparse()),
            (2, stage(stretch(11, 3), 1, &[])),
            (3, stage(stretch(10, 3), 1, &[])),
            (4, stage(stretch(1, 3), 1, &[])),
            (5, stage(stretch(11, 1), 4, &[])),
            (6, stage(stretch(10, 1), 4, &[])),
        ];
        // Ten reversals read each of those 1024 times.
        for (first, under) in [(10, 2), (30, 3), (50, 5), (70, 6)] {
            for node in first..first + 10 {
                let main = if node == first { under } else { node - 1 };
                nodes.push((node, stage(Transform::Reverse, main, &[])));
            }
        }
        let project = song(nodes);
        assert_eq!(work(&project, 19, 0), refused(19));
        assert_eq!(work(&project, 59, 0), refused(59));
        for (node, step) in [(39, 0), (39, 1), (39, 2), (79, 0), (79, 1), (79, 2)] {
            let (read, steps) = work(&project, node, step);
            assert!(read.is_ok() && most(&steps) <= FASTEST, "{node} at {step}");
        }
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
        assert_eq!(work(&project, 5, 0), refused(5));
        // The five come to 512 steps of the notes for one, and the stretches between
        // are not read.
        let (read, steps) = work(&project, 6, 0);
        assert_eq!(read, Ok(1));
        assert_eq!(steps, HashMap::from([(n(6), 1), (n(1), 512)]));
    }

    #[test]
    fn a_step_reads_no_more_of_any_input_than_the_fastest_by_every_way_it_reads() {
        // Each stage reads the one before it through a stretch of sixteen, by a side:
        // the gate of a mask, a side of a stack, the other input of a join.
        let mask = |gate| stage(Transform::Mask, 1, &[gate]);
        let stack = |side| stage(Transform::Stack, 1, &[side]);
        let join = |side| stage(Transform::Concat, 1, &[side]);
        for side in [mask, stack, join] {
            let mut nodes = vec![(1, sparse()), (2, sparse())];
            for level in 0..4 {
                let (fast, by) = (10 + 2 * level, 11 + 2 * level);
                let below = if level == 0 { 2 } else { by - 2 };
                nodes.push((fast, stage(stretch(16, 1), below, &[])));
                nodes.push((by, side(fast)));
            }
            let project = song(nodes);
            // Three deep, a step reads up to 4096 steps of what is under them all.
            let (read, steps) = work(&project, 15, 0);
            assert!(read.is_ok());
            assert!(most(&steps) <= FASTEST);
            assert_eq!(work(&project, 17, 0), refused(17));
        }
    }

    #[test]
    fn a_chain_of_stages_that_each_read_two_steps_is_refused_past_the_fastest() {
        // A reversal, a swing and a ratchet read two steps of their input for one:
        // twelve read up to 4096.
        let twice = [
            Transform::Reverse,
            Transform::Swing { amount: 0.25 },
            Transform::Ratchet { count: 2 },
        ];
        for stage_of in twice {
            let mut nodes = vec![(1, sparse())];
            for node in 2..=14 {
                nodes.push((node, stage(stage_of.clone(), node - 1, &[])));
            }
            let project = song(nodes);
            let (read, steps) = work(&project, 13, 100);
            assert!(read.is_ok());
            assert!(most(&steps) <= FASTEST);
            assert_eq!(work(&project, 14, 100), refused(14));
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
    fn an_arpeggio_reads_as_far_back_as_a_gate_lasts_and_counts_it_in_its_pace() {
        use crate::fixture::held_for;
        use cadence_model::material::transform::ArpMode;
        let arp = || Transform::Arp {
            mode: ArpMode::Up,
            rate: 1,
        };
        // Two phrases that come round together after 65280 steps, one held long.
        let held: Vec<_> = (0..255).map(|step| (step, held_for(1, 8.0))).collect();
        let nodes = [
            (1, notes(255, &held)),
            (2, notes(256, &[(0, degree(3))])),
            (3, stage(Transform::Stack, 1, &[2])),
            (4, stage(arp(), 3, &[])),
            (5, stage(stretch(16, 1), 3, &[])),
            (6, stage(arp(), 5, &[])),
            (7, stage(stretch(16, 1), 6, &[])),
            (8, stage(arp(), 7, &[])),
            (9, stage(stretch(16, 1), 4, &[])),
            (10, stage(arp(), 9, &[])),
            (11, stage(stretch(16, 1), 10, &[])),
            (12, stage(arp(), 11, &[])),
            (13, stage(stretch(7, 1), 3, &[])),
            (14, stage(stretch(9, 1), 13, &[])),
            (15, stage(arp(), 14, &[])),
            (16, stage(stretch(4, 1), 5, &[])),
            (17, stage(arp(), 16, &[])),
        ];
        let project = song(nodes);
        let longest = NoteGate::MAX.as_f32() as u64 + 1;
        let (read, steps) = work(&project, 4, 300);
        assert!(read.is_ok());
        assert_eq!(steps[&n(3)], longest);
        let (read, steps) = work(&project, 6, 300);
        assert!(read.is_ok());
        assert_eq!(steps[&n(3)], longest * 16);
        let (read, steps) = work(&project, 15, 300);
        assert!(read.is_ok());
        assert_eq!(steps[&n(3)], longest * 63);
        // An arpeggio of an arpeggio sixteen times as fast, and one of a stretch of 64,
        // read past the fastest, and are refused before they read.
        for past in [8, 10, 12, 17] {
            assert_eq!(work(&project, past, 300), refused(past));
        }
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
    fn a_nodes_mode_and_pace_are_its_own_in_each_instance() {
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
        let paced = walk.pace(n(8), &song_place, Reading::Stream);
        assert_eq!(paced, Ok(16));
        let paced = walk.pace(n(8), &in_instance, Reading::Stream);
        assert_eq!(paced, Err(Unread::TooFast(n(8))));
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
