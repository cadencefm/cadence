//! What a material node yields, what each transform needs of it, and how a
//! node's kind and period are resolved in one walk.
//!
//! A transform is defined once, against what it needs: something placed in
//! time, something with a pitch, something with a level, something made of
//! separate occurrences. A kind of yield offers some of those. Whether a
//! transform applies to a kind is then a fact about the two, read from one
//! table, and plain audio is a second thing that has a pitch and a level
//! instead of a second copy of every transform.

use std::collections::HashMap;
use std::ops::Range;

use crate::NodeId;

/// What a node yields over a span of the song.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Notes for a rack's voices.
    Notes,
    /// Hits and rests on the step grid.
    Rhythm,
    /// A curve of numbers.
    Values(ValueUnit),
    /// Spans of recordings placed in time.
    Audio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueUnit {
    Normalized,
    Degrees,
}

/// What a transform needs of its main input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// To be placed in time. Every kind is.
    Time,
    /// To be made of occurrences that can each be kept or dropped.
    Occurrences,
    /// To have a pitch that moves by semitones.
    Pitch,
    /// To have a level.
    Level,
    /// To be notes: a place within the step, a gate, a chord, a degree.
    Notes,
    /// To be a curve in this unit.
    Curve(ValueUnit),
}

impl Kind {
    /// The one table of what each kind offers.
    pub const fn offers(self, need: Need) -> bool {
        match (need, self) {
            (Need::Time, _) => true,
            (Need::Occurrences, Kind::Notes | Kind::Rhythm | Kind::Audio) => true,
            (Need::Pitch | Need::Level, Kind::Notes | Kind::Audio) => true,
            (Need::Notes, Kind::Notes) => true,
            (Need::Curve(want), Kind::Values(unit)) => want as u8 == unit as u8,
            _ => false,
        }
    }

    const fn marks_time(self) -> bool {
        matches!(self, Kind::Notes | Kind::Rhythm)
    }
}

/// What a side input must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Curve(ValueUnit),
    /// Anything that says when: a rhythm or notes.
    Gate,
    /// The same kind as the main input.
    Same,
}

/// How many side inputs a transform takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sides {
    pub each: Side,
    pub at_least: usize,
    pub at_most: usize,
}

const NO_SIDES: Sides = Sides {
    each: Side::Same,
    at_least: 0,
    at_most: 0,
};

const fn one(each: Side) -> Sides {
    Sides {
        each,
        at_least: 1,
        at_most: 1,
    }
}

/// The transforms, with only the settings that affect typing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Transform {
    Shift,
    Reverse,
    TimeScale { num: u16, den: u16 },
    Every { interval: u16 },
    Concat,
    Stack,
    Chance,
    Transpose,
    Dynamics,
    Mask,
    Swing,
    Ratchet,
    Shape,
    Control,
    Follow,
    Arp,
    RangeFold,
    NotesFromValues,
}

impl Transform {
    /// What it needs of its main input.
    pub const fn needs(self) -> Need {
        use Transform::*;
        match self {
            Shift | Reverse | TimeScale { .. } | Every { .. } | Concat => Need::Time,
            Chance => Need::Occurrences,
            Transpose => Need::Pitch,
            Dynamics => Need::Level,
            Stack | Mask | Swing | Ratchet | Shape | Control => Need::Notes,
            Follow | Arp | RangeFold => Need::Notes,
            NotesFromValues => Need::Curve(ValueUnit::Degrees),
        }
    }

    pub const fn sides(self) -> Sides {
        use Transform::*;
        match self {
            Every { .. } => one(Side::Same),
            Concat | Stack => Sides {
                each: Side::Same,
                at_least: 0,
                at_most: 7,
            },
            Mask | NotesFromValues => one(Side::Gate),
            Follow => one(Side::Curve(ValueUnit::Degrees)),
            Control => one(Side::Curve(ValueUnit::Normalized)),
            Shape => Sides {
                each: Side::Curve(ValueUnit::Normalized),
                at_least: 1,
                at_most: 2,
            },
            _ => NO_SIDES,
        }
    }

    /// What it yields from a main input of this kind.
    const fn yields(self, main: Kind) -> Kind {
        match self {
            Transform::NotesFromValues => Kind::Notes,
            _ => main,
        }
    }

    /// How long it takes to come round, given its inputs' periods.
    fn period(self, main: u64, sides: &[u64]) -> Option<u64> {
        use Transform::*;
        match self {
            TimeScale { num, den } => {
                let (num, den) = (u64::from(num.max(1)), u64::from(den.max(1)));
                Some((lcm(main.checked_mul(den)?, num)? / num).max(1))
            }
            Swing => lcm(main, 2),
            Every { interval } => lcm(main.checked_mul(u64::from(interval.max(1)))?, sides[0]),
            Concat => sides
                .iter()
                .try_fold(main, |total, &side| total.checked_add(side)),
            _ => sides
                .iter()
                .try_fold(main, |period, &side| lcm(period, side)),
        }
    }
}

/// Which recording. One identity for a sampler's file, a take's recording
/// and an audio node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AudioId(pub u64);

/// What a recording does when the time it is given is not the time it took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Stretched to fit; its pitch stays.
    Stretch,
    /// Played faster or slower; its pitch moves with it.
    Varispeed,
    /// Played at its own speed and cut off or left short.
    Natural,
}

/// The definition of a node.
#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Notes {
        steps: u32,
    },
    Rhythm {
        steps: u32,
    },
    Values {
        unit: ValueUnit,
        period: u32,
    },
    Audio {
        audio: AudioId,
        frames: Range<u64>,
        steps: u32,
        fit: Fit,
    },
    Apply {
        transform: Transform,
        main: NodeId,
        sides: Vec<NodeId>,
    },
}

/// A node's kind and how many steps it takes to come round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub kind: Kind,
    pub period: u64,
}

/// Why a graph does not resolve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mistyped {
    Missing(NodeId),
    Cycle(NodeId),
    /// The transform needs something its main input's kind does not offer.
    Lacks {
        node: NodeId,
        need: Need,
        kind: Kind,
    },
    SideCount {
        node: NodeId,
        sides: Sides,
    },
    Side {
        node: NodeId,
        want: Side,
        kind: Kind,
    },
    TooLong(NodeId),
}

#[derive(Default)]
pub struct Graph {
    nodes: HashMap<NodeId, Body>,
}

impl Graph {
    pub fn put(&mut self, id: NodeId, body: Body) {
        self.nodes.insert(id, body);
    }

    /// Resolves one node. Every transform is typed by the same few lines:
    /// nothing here names a transform.
    pub fn resolve(&self, id: NodeId) -> Result<Resolved, Mistyped> {
        self.walk(id, &mut Vec::new(), &mut HashMap::new())
    }

    fn walk(
        &self,
        id: NodeId,
        path: &mut Vec<NodeId>,
        seen: &mut HashMap<NodeId, Resolved>,
    ) -> Result<Resolved, Mistyped> {
        if let Some(&resolved) = seen.get(&id) {
            return Ok(resolved);
        }
        if path.contains(&id) {
            return Err(Mistyped::Cycle(id));
        }
        let resolved = match self.nodes.get(&id).ok_or(Mistyped::Missing(id))? {
            Body::Notes { steps } => Resolved {
                kind: Kind::Notes,
                period: u64::from(*steps),
            },
            Body::Rhythm { steps } => Resolved {
                kind: Kind::Rhythm,
                period: u64::from(*steps),
            },
            Body::Values { unit, period } => Resolved {
                kind: Kind::Values(*unit),
                period: u64::from(*period),
            },
            Body::Audio { steps, .. } => Resolved {
                kind: Kind::Audio,
                period: u64::from(*steps),
            },
            Body::Apply {
                transform,
                main,
                sides,
            } => {
                path.push(id);
                let main = self.walk(*main, path, seen)?;
                let need = transform.needs();
                if !main.kind.offers(need) {
                    return Err(Mistyped::Lacks {
                        node: id,
                        need,
                        kind: main.kind,
                    });
                }
                let wants = transform.sides();
                if !(wants.at_least..=wants.at_most).contains(&sides.len()) {
                    return Err(Mistyped::SideCount {
                        node: id,
                        sides: wants,
                    });
                }
                let mut periods = Vec::with_capacity(sides.len());
                for &side in sides {
                    let side = self.walk(side, path, seen)?;
                    let fits = match wants.each {
                        Side::Curve(unit) => side.kind == Kind::Values(unit),
                        Side::Gate => side.kind.marks_time(),
                        Side::Same => side.kind == main.kind,
                    };
                    if !fits {
                        return Err(Mistyped::Side {
                            node: id,
                            want: wants.each,
                            kind: side.kind,
                        });
                    }
                    periods.push(side.period);
                }
                path.pop();
                let period = transform
                    .period(main.period, &periods)
                    .ok_or(Mistyped::TooLong(id))?;
                Resolved {
                    kind: transform.yields(main.kind),
                    period,
                }
            }
        };
        seen.insert(id, resolved);
        Ok(resolved)
    }
}

/// One span of a recording, placed in time. What an audio node yields, as a
/// note is what a notes node yields. The evaluator moves these about and
/// never touches a sample: the engine reads the recording when it plays one.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub audio: AudioId,
    /// The frames of the recording it reads.
    pub frames: Range<u64>,
    /// Where it starts, in steps.
    pub at: f64,
    /// How long it is given, in steps.
    pub length: f64,
    pub fit: Fit,
    pub reversed: bool,
    /// How far its pitch is moved, in semitones, its length unchanged.
    pub pitch: f32,
    pub gain: f32,
}

/// A change of place in time, over a period. Shift, reverse and time-scale
/// are each one of these, for every kind of yield.
#[derive(Clone, Copy, Debug)]
pub enum Remap {
    Shift { steps: f64 },
    Reverse,
    Scale { num: u16, den: u16 },
}

/// Something placed in time.
pub trait Timed {
    fn remap(&mut self, remap: Remap, period: f64);
}

/// Something with a pitch.
pub trait Pitched {
    fn transpose(&mut self, semitones: f32);
}

/// Something with a level.
pub trait Levelled {
    fn scale_level(&mut self, by: f32);
}

impl Timed for Region {
    fn remap(&mut self, remap: Remap, period: f64) {
        match remap {
            Remap::Shift { steps } => self.at = (self.at + steps).rem_euclid(period),
            Remap::Reverse => {
                self.at = period - (self.at + self.length);
                self.reversed = !self.reversed;
            }
            Remap::Scale { num, den } => {
                let by = f64::from(den) / f64::from(num);
                self.at *= by;
                self.length *= by;
            }
        }
    }
}

impl Pitched for Region {
    fn transpose(&mut self, semitones: f32) {
        self.pitch += semitones;
    }
}

impl Levelled for Region {
    fn scale_level(&mut self, by: f32) {
        self.gain *= by;
    }
}

fn lcm(a: u64, b: u64) -> Option<u64> {
    fn gcd(a: u64, b: u64) -> u64 {
        if b == 0 {
            a
        } else {
            gcd(b, a % b)
        }
    }
    (a / gcd(a, b).max(1)).checked_mul(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: NodeId = NodeId(1);
    const HITS: NodeId = NodeId(2);
    const TAKE: NodeId = NodeId(3);
    const NODE: NodeId = NodeId(9);

    fn graph() -> Graph {
        let mut graph = Graph::default();
        graph.put(NOTES, Body::Notes { steps: 16 });
        graph.put(HITS, Body::Rhythm { steps: 12 });
        graph.put(
            TAKE,
            Body::Audio {
                audio: AudioId(7),
                frames: 0..96_000,
                steps: 32,
                fit: Fit::Stretch,
            },
        );
        graph
    }

    fn apply(transform: Transform, main: NodeId, sides: &[NodeId]) -> Result<Resolved, Mistyped> {
        let mut graph = graph();
        graph.put(
            NODE,
            Body::Apply {
                transform,
                main,
                sides: sides.to_vec(),
            },
        );
        graph.resolve(NODE)
    }

    #[test]
    fn a_transform_applies_to_every_kind_that_offers_what_it_needs() {
        for main in [NOTES, TAKE] {
            assert!(apply(Transform::Transpose, main, &[]).is_ok());
            assert!(apply(Transform::Dynamics, main, &[]).is_ok());
        }
        for main in [NOTES, HITS, TAKE] {
            assert!(apply(Transform::Reverse, main, &[]).is_ok());
            assert!(apply(Transform::Chance, main, &[]).is_ok());
        }
        assert_eq!(
            apply(Transform::Transpose, HITS, &[]),
            Err(Mistyped::Lacks {
                node: NODE,
                need: Need::Pitch,
                kind: Kind::Rhythm
            })
        );
    }

    #[test]
    fn pitch_logic_is_for_notes_alone() {
        for transform in [Transform::Arp, Transform::RangeFold] {
            assert_eq!(
                apply(transform, TAKE, &[]),
                Err(Mistyped::Lacks {
                    node: NODE,
                    need: Need::Notes,
                    kind: Kind::Audio
                })
            );
        }
    }

    #[test]
    fn audio_joins_audio_and_nothing_else() {
        let joined = apply(Transform::Concat, TAKE, &[TAKE]).unwrap();
        assert_eq!(
            joined,
            Resolved {
                kind: Kind::Audio,
                period: 64
            }
        );
        assert_eq!(
            apply(Transform::Concat, TAKE, &[NOTES]),
            Err(Mistyped::Side {
                node: NODE,
                want: Side::Same,
                kind: Kind::Notes
            })
        );
    }

    #[test]
    fn half_speed_audio_takes_twice_the_steps_and_reads_the_same_frames() {
        let slowed = apply(Transform::TimeScale { num: 1, den: 2 }, TAKE, &[]).unwrap();
        assert_eq!(
            slowed,
            Resolved {
                kind: Kind::Audio,
                period: 64
            }
        );

        let mut region = region();
        region.remap(Remap::Scale { num: 1, den: 2 }, 32.0);
        assert_eq!((region.at, region.length), (8.0, 16.0));
        assert_eq!(region.frames, 0..24_000);
    }

    #[test]
    fn reversing_a_region_twice_leaves_it_as_it_was() {
        let mut twice = region();
        twice.remap(Remap::Reverse, 32.0);
        assert_eq!((twice.at, twice.reversed), (20.0, true));
        twice.remap(Remap::Reverse, 32.0);
        assert_eq!(twice, region());
    }

    #[test]
    fn pitch_and_level_move_without_moving_time() {
        let mut moved = region();
        moved.transpose(7.0);
        moved.scale_level(0.5);
        assert_eq!((moved.pitch, moved.gain), (7.0, 0.5));
        assert_eq!((moved.at, moved.length), (4.0, 8.0));
    }

    fn region() -> Region {
        Region {
            audio: AudioId(7),
            frames: 0..24_000,
            at: 4.0,
            length: 8.0,
            fit: Fit::Stretch,
            reversed: false,
            pitch: 0.0,
            gain: 1.0,
        }
    }
}
