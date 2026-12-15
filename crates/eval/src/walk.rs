//! The one walk of the graph.
//!
//! Whatever a node yields — a curve, hits or notes — it is read by `Walk::read`: the
//! node that stands in for it is found, a stage switched off is passed through, and a
//! stage that only changes when its input is read sends the reading on at another time.
//! What differs from one yield to the next is on `Yield`: what a written node gives,
//! what a stretch and a reversal mean for it, and the stages only it has.

use crate::clock;
use crate::notes::Sounding;
use crate::trail::{Seen, Trail};
use cadence_id::{InstanceId, ItemId, NodeId, RackId};
use cadence_model::address::Target;
use cadence_model::arrangement::laid::Laid;
use cadence_model::material::node::Body;
use cadence_model::material::nodes::{Mistyped, Resolved, MAX_CHAIN, MAX_DEPTH};
use cadence_model::material::transform::{NodeParam, Transform};
use cadence_model::project::Parts;
use cadence_model::scope::Scope;
use cadence_music::curve::ValueMode;
use cadence_sound::control::Control;
use cadence_sound::filter_grooves::GrooveBank;
use std::collections::HashMap;

/// Why a node could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    /// The graph does not hold together where it was read.
    Mistyped(Mistyped),
    /// A node was asked for something its kind does not yield.
    Kind(NodeId),
}

impl From<Mistyped> for Unread {
    fn from(why: Mistyped) -> Self {
        Self::Mistyped(why)
    }
}

impl std::fmt::Display for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Mistyped(why) => write!(f, "the graph does not hold together: {why:?}"),
            Self::Kind(node) => write!(f, "node {node} does not yield what was asked of it"),
        }
    }
}

impl std::error::Error for Unread {}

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
}

impl<'a> Seat<'a> {
    pub fn place(&self) -> &Place<'a> {
        &self.place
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
}

/// What a node yields, and what is particular to reading it.
pub(crate) trait Yield<'a>: Sized {
    /// When it is read: a point of time for a curve, a step for a stream.
    type When: Copy;

    /// The step a reading falls in.
    fn step(when: Self::When) -> i64;

    /// The same reading so many steps on.
    fn moved(when: Self::When, steps: i64) -> Self::When;

    /// A reading's place on the clock of what is read, in steps.
    fn time(when: Self::When) -> f64;

    /// What a trail of readings shows of this one.
    fn seen(&self) -> Seen<'a>;

    /// What was read here before, when that is kept.
    fn recalled(_walk: &Walk<'a>, _key: (NodeId, Self::When), _seat: &Seat<'a>) -> Option<Self> {
        None
    }

    /// Keeps what was read here.
    fn kept(&self, _walk: &mut Walk<'a>, _key: (NodeId, Self::When), _seat: &Seat<'a>) {}

    /// What a node that is no transform yields.
    fn written(
        walk: &mut Walk<'a>,
        id: NodeId,
        body: &'a Body,
        when: Self::When,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Self, Unread>;

    /// Its input stretched by `num / den`.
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
        period: u64,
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
    pub(crate) grooves: &'a GrooveBank,
    /// Where along its dial a hand holds each target, the last said first to count.
    pub(crate) held: &'a [(Target, f32)],
    resolved: HashMap<(NodeId, Option<InstanceId>), Resolved>,
    taken: HashMap<(NodeId, Option<InstanceId>), Taken>,
    /// The control of a rack each control stage has been found to name, or that it
    /// names none.
    pub(crate) named: HashMap<(RackId, NodeId), Option<Control>>,
    pub(crate) notes: HashMap<Remembered, Vec<Sounding<'a>>>,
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
        Self {
            parts,
            grooves,
            held,
            resolved: HashMap::new(),
            taken: HashMap::new(),
            named: HashMap::new(),
            notes: HashMap::new(),
            trail: None,
        }
    }

    pub fn parts(&self) -> Parts<'a> {
        self.parts
    }

    /// The seat a reading takes at a song step. Nothing where `whose` has none: an
    /// item before the first step it shows at.
    pub fn seat(&mut self, whose: Whose<'a>, song_step: u64) -> Option<Seat<'a>> {
        let place = |scope, harmony| Place {
            scope,
            song_step: Some(song_step),
            harmony,
        };
        let (scope, played) = match whose {
            Whose::Alone => return Some(self.alone()),
            Whose::Song => (self.parts.scope_at(song_step), None),
            Whose::Item { from, .. } if song_step < u64::from(from) => return None,
            Whose::Item { laid, .. } => {
                let played = laid.item().play().map(|play| play.node);
                (self.parts.scope_of(&laid, song_step), played)
            }
            Whose::Launch { node } => (self.parts.scope_at(song_step), Some(node)),
        };
        let follows = played.is_some_and(|node| self.takes(node, &scope).harmony);
        let followed = scope.harmony().filter(|_| follows);
        let moved = followed.and_then(|(curve, origin)| {
            let seat = Seat {
                whose: Whose::Song,
                place: place(scope, 0),
            };
            let time = song_step.saturating_sub(u64::from(origin)) as f64;
            self.read::<f32>(curve, time, &seat, 0).ok()
        });
        let harmony = moved.map_or(0, |degrees| degrees.round() as i32);
        let place = place(scope, harmony);
        Some(Seat { whose, place })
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
        }
    }

    /// The seat a step before. A node read for itself is read in the same place at
    /// every step.
    pub(crate) fn before(&mut self, seat: &Seat<'a>) -> Option<Seat<'a>> {
        match seat.place.song_step {
            None => Some(*seat),
            Some(step) => self.seat(seat.whose, step.checked_sub(1)?),
        }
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

    /// Whether a curve moves between its points in a place, or holds each until the
    /// next. A stage that changes time keeps what its input does, and one that plays
    /// several inputs moves if any of them does.
    pub(crate) fn mode(&self, id: NodeId, place: &Place<'a>, depth: usize) -> ValueMode {
        let scope = &place.scope;
        let read = self.stood_in(id, scope).ok().filter(|_| depth < MAX_DEPTH);
        let body = read.and_then(|read| Some(self.parts.nodes.get(read)?.body()));
        match body {
            Some(Body::Values { mode, .. }) => *mode,
            Some(body @ Body::Apply { .. }) => {
                let mut carried = body.carried();
                let moving =
                    carried.any(|input| self.mode(input, place, depth + 1) == ValueMode::Ramp);
                if moving {
                    ValueMode::Ramp
                } else {
                    ValueMode::Hold
                }
            }
            _ => ValueMode::Hold,
        }
    }

    /// How many steps of what a node is made from pass in one of its own, in a place:
    /// the stretches along its main input, one after another. A stage switched off
    /// stretches nothing. Nothing when they come to more than a [`Rate`] holds.
    pub(crate) fn rate(&self, id: NodeId, place: &Place<'a>, depth: usize) -> Option<Rate> {
        let read = self.stood_in(id, &place.scope).ok();
        let read = read.filter(|_| depth < MAX_DEPTH);
        let body = read.and_then(|read| Some(self.parts.nodes.get(read)?.body()));
        let Some(Body::Apply {
            transform,
            bypassed,
            main,
            ..
        }) = body
        else {
            return Some(Rate::UNITY);
        };
        let rate = self.rate(*main, place, depth + 1)?;
        match transform {
            Transform::TimeScale { num: by, den: over } if !bypassed => rate.then(*by, *over),
            _ => Some(rate),
        }
    }

    /// One of a stage's settings in a place: what moves it there, or what is written.
    pub(crate) fn setting(&mut self, id: NodeId, param: NodeParam, seat: &Seat<'a>) -> f32 {
        let address = cadence_model::address::Address::Node { node: id, param };
        let value = self.value(address, seat.place.song_step.into());
        let spec = param.spec();
        spec.span().clamp(value.unwrap_or(spec.default()))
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
        let noted = self.trail.as_mut();
        let noted = noted.map(|trail| trail.begin(asked, id, Y::time(when)));
        let recalled = Y::recalled(self, (id, when), seat);
        let again = recalled.is_some();
        let read = match recalled {
            Some(read) => Ok(read),
            None => self.made(id, when, seat, depth),
        };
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
                    let steps = self.setting(id, NodeParam::ShiftSteps, seat).round() as i64;
                    self.read(*main, Y::moved(when, -steps), seat, deeper)?
                }
                Transform::Every { interval } => {
                    let period = self.resolved(*main, &seat.place)?.period;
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
                        lengths.push(self.resolved(input, &seat.place)?.period);
                    }
                    let (index, began) = clock::joined(Y::step(when), &lengths);
                    let input = inputs.copied().nth(index).unwrap_or(*main);
                    self.read(input, Y::moved(when, -began), seat, deeper)?
                }
                Transform::TimeScale { num, den } => {
                    Y::stretched(self, *main, (*num, *den), when, seat, deeper)?
                }
                Transform::Reverse => {
                    let period = self.resolved(*main, &seat.place)?.period;
                    Y::reversed(self, *main, period, when, seat, deeper)?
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
        read.kept(self, (id, when), seat);
        Ok(read)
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{
        curve, degree, degrees, in_section, instance, key, n, notes, rhythm, section, song, stage,
    };
    use crate::stream::Hit;
    use cadence_id::id;
    use cadence_model::arrangement::section::{Instance, Section, Setting, SettingsRef};
    use cadence_model::arrangement::Edit as Arrange;
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::project::Edit;
    use cadence_model::song::Edit as Song;
    use cadence_music::curve::ValueMode;
    use cadence_music::pitch::Pitch;
    use cadence_music::scale::Scale;
    use cadence_notation::name;

    #[test]
    fn a_node_is_read_as_what_stands_in_for_it_where_an_instance_says_so() {
        let section = id!(SectionId(1));
        let instance = id!(InstanceId(1));
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, notes(1, &[(0, degree(5))])),
            (3, stage(Transform::Transpose { semitones: 12 }, 1, &[])),
        ];
        let edits = [
            Arrange::AddSection(Section::new(section, name!("Turn"), 4)),
            Arrange::AddInstance(Instance::new(instance, section, 8)),
            Arrange::Setting {
                at: SettingsRef::Instance(instance),
                setting: Setting::StandIn {
                    node: n(1),
                    stand_in: Some(n(2)),
                },
            },
        ];
        let project = song(nodes).edited(edits.map(Edit::Arrangement)).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let mut sounded = |song_step: u64| {
            let seat = walk.seat(Whose::Song, song_step).unwrap();
            let read = walk.notes(n(3), song_step as i64, &seat).unwrap();
            read[0].sounded().lead().pitch.get()
        };
        assert_eq!((sounded(7), sounded(8), sounded(12)), (72, 79, 72));
        // A trail says both which node was asked for and which was read in its place.
        let seat = walk.seat(Whose::Song, 8).unwrap();
        let (_, trail) = walk.traced(|walk| walk.notes(n(3), 8, &seat));
        let read: Vec<_> = trail.iter().map(|read| (read.asked, read.node)).collect();
        assert_eq!(read, [(n(3), n(3)), (n(1), n(2))]);
    }

    #[test]
    fn a_chain_of_as_many_stand_ins_as_a_project_holds_is_read_to_its_end() {
        let section = id!(SectionId(1));
        let instance = id!(InstanceId(1));
        for links in [MAX_CHAIN - 1, MAX_CHAIN] {
            // Each node of the chain is the first degree but its end, the fifth.
            let end = links as u64 + 1;
            let written = |at| match at == end {
                true => degree(5),
                false => degree(1),
            };
            let nodes = (1..=end).map(|at| (at, notes(1, &[(0, written(at))])));
            let stand_in = |at: u64| Arrange::Setting {
                at: SettingsRef::Instance(instance),
                setting: Setting::StandIn {
                    node: n(at),
                    stand_in: Some(n(at + 1)),
                },
            };
            let edits = [
                Arrange::AddSection(Section::new(section, name!("Turn"), 4)),
                Arrange::AddInstance(Instance::new(instance, section, 8)),
            ];
            let edits = edits.into_iter().chain((1..end).map(stand_in));
            let project = song(nodes).edited(edits.map(Edit::Arrangement)).unwrap();
            let grooves = GrooveBank::empty();
            let mut walk = Walk::new(project.parts(), &grooves);
            let seat = walk.seat(Whose::Song, 8).unwrap();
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
        assert_eq!(walk.before(&alone), Some(alone));
        let first = walk.seat(Whose::Song, 0).unwrap();
        let second = walk.seat(Whose::Song, 1).unwrap();
        assert_eq!(walk.before(&first), None);
        assert_eq!(walk.before(&second), Some(first));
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
            let seat = walk.seat(whose, 16).unwrap();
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
            let seat = walk.seat(whose, 16).unwrap();
            let read = walk.notes(n(1), 16, &seat).unwrap();
            read[0].sounded().lead().pitch.get()
        };
        assert_eq!(sounded(Whose::Alone), 62);
        // Read where the song is, it is in the section's key; launched there, it
        // follows the section's harmony as well.
        let launched = Whose::Launch { node: n(1) };
        assert_eq!((sounded(Whose::Song), sounded(launched)), (67, 74));
    }
}
