//! Songs of a shape, made at a size, to count what checking them reads otherwise than
//! the song as each grows.
//!
//! Every shape plays on one lane of one rack, and its places are sections and instances
//! as [`Places`] lays them out. Each node is named, so that it is kept though nothing
//! reads it.

use super::*;
use crate::arrangement::section::{Settings, StandIn};
use crate::arrangement::sheet::Sheet;
use crate::material::node::MAX_LITERAL_STEPS;
use crate::material::nodes::Nodes;
use crate::material::transform::NodeParam;
use cadence_music::note::Written;

/// The rack every shape plays.
const RACK: RackId = id!(RackId(1));
/// The one lane every shape plays on.
const LANE: LaneId = id!(LaneId(1));
/// One node fewer than a node may have below what reads it, itself included.
const DEEP: u64 = 31;
/// The most inputs a join or a stack takes.
const INPUTS: u64 = 16;

/// Where a song's settings are held: so many sections, and so many instances placed one
/// after another a bar each, the instance at place `i` among them of section
/// `i % sections`. Each place is counted among them all: every section, then every
/// instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Places {
    pub(super) sections: u64,
    pub(super) instances: u64,
}

impl Places {
    /// `instances` instances, and a section for every four of them.
    pub(super) const fn quartered(instances: u64) -> Self {
        Self {
            sections: instances / 4,
            instances,
        }
    }

    /// How many places there are, sections and instances alike.
    pub(super) const fn count(self) -> u64 {
        self.sections + self.instances
    }
}

/// Each place stands a rhythm of its own in for another of its own: two rhythms for
/// each place.
pub(super) fn stand_in_each(places: Places) -> Shape {
    Shape {
        nodes: (1..=2 * places.count()).map(|id| rhythm(id, 1)).collect(),
        places,
        settings: Box::new(|place| standing([(1 + 2 * place, 2 + 2 * place)])),
        ..Shape::default()
    }
}

/// `chains` chains of a phrase transposed again and again, each as deep as a node may be
/// below what reads it. Each place stands in for the roots of `each` chains of the first
/// half with the roots of as many of the second, different ones in turn.
pub(super) fn deep_chains_stood_in(places: Places, chains: u64, each: u64) -> Shape {
    let half = chains / 2;
    let link = |index: u64| {
        let (chain, link, id) = (index / DEEP, index % DEEP, 1 + index);
        match link {
            0 => phrase(id, 16 + chain as u32),
            _ => applied(id, Transform::Transpose { semitones: 1 }, id - 1, &[]),
        }
    };
    let root = |chain: u64| 1 + DEEP * chain;
    Shape {
        nodes: (0..chains * DEEP).map(link).collect(),
        places,
        settings: Box::new(move |place| {
            let chain = |held: u64| (place + held) % half;
            standing((0..each).map(|held| (root(chain(held)), root(half + chain(held)))))
        }),
        ..Shape::default()
    }
}

/// `each` rhythms, read sixteen at a time by as many stacks, and sixteen rhythms more;
/// each place stands one of the sixteen in for every one of the first, a different
/// one for each in turn and otherwise in each place, so that no two of any sixteen places
/// in a row read alike.
pub(super) fn many_stood_in(places: Places, each: u64) -> Shape {
    const OTHERS: u64 = 16;
    let made = |id: u64| match id {
        _ if id <= each + OTHERS => rhythm(id, 1 + id as usize % 4),
        _ => {
            let first = |offset: u64| 1 + (id * INPUTS + offset) % each;
            let sides: Vec<_> = (1..INPUTS).map(first).collect();
            applied(id, Transform::Stack, first(0), &sides)
        }
    };
    Shape {
        nodes: (1..=2 * each + OTHERS).map(made).collect(),
        places,
        settings: Box::new(move |place| {
            standing((1..=each).map(|node| (node, each + 1 + (node + place) % OTHERS)))
        }),
        ..Shape::default()
    }
}

/// `nodes` nodes: seventeen rhythms, each as long as its identity, and the rest each
/// reversing the first, which each place stands in for with one of the other sixteen in
/// turn.
pub(super) fn one_stood_in_everywhere(nodes: u64, places: Places) -> Shape {
    const OTHERS: u64 = 16;
    let made = |id: u64| match id {
        1..=OTHERS => rhythm(id, id as usize),
        _ if id == OTHERS + 1 => rhythm(id, id as usize),
        _ => applied(id, Transform::Reverse, 1, &[]),
    };
    Shape {
        nodes: (1..=nodes).map(made).collect(),
        places,
        settings: Box::new(|place| standing([(1, 2 + place % OTHERS)])),
        ..Shape::default()
    }
}

/// Every place stands two curves in, each for one of `alternatives` others of the same
/// length, so that up to the square of `alternatives` places read otherwise than each
/// other; `readers` curves join sixteen of the two end to end, and a modulation moves
/// a rhythm by the first of them, so that every place is followed for a modulation too.
pub(super) fn alike(places: Places, readers: u64, alternatives: u64) -> Shape {
    let first = 3 + alternatives;
    let next = first + readers;
    let made = |id: u64| match id {
        _ if id < first => curve(id, 16),
        _ if id < next => {
            let reader = id - first;
            let sides: Vec<u64> = (1..INPUTS).map(|k| 1 + (reader + k) % 2).collect();
            applied(id, Transform::Concat, 1 + reader % 2, &sides)
        }
        _ if id == next => rhythm(id, 4),
        _ => applied(id, Transform::Shift { steps: 0 }, next, &[]),
    };
    Shape {
        nodes: (1..=next + 1).map(made).collect(),
        places,
        settings: Box::new(move |place| {
            let (one, two) = (place % alternatives, place / alternatives % alternatives);
            standing([(1, 3 + one), (2, 3 + two)])
        }),
        modulations: vec![moving(next + 1, first)],
        ..Shape::default()
    }
}

/// One curve that `readers` joins of sixteen read, which each place stands in for with a
/// curve of a length of its own: every place reads every join otherwise than every
/// other place does.
pub(super) fn every_place_otherwise(places: Places, readers: u64) -> Shape {
    let first = 2 + places.count();
    let made = |id: u64| match id {
        1 => curve(id, 16),
        _ if id < first => curve(id, 15 + id as u32),
        _ => applied(id, Transform::Concat, 1, &[1; INPUTS as usize - 1]),
    };
    Shape {
        nodes: (1..first + readers).map(made).collect(),
        places,
        settings: Box::new(|place| standing([(1, 2 + place)])),
        ..Shape::default()
    }
}

/// One phrase that `readers` transpositions read, which each place stands in for with a
/// phrase of a length of its own.
pub(super) fn shared_root(places: Places, readers: u64) -> Shape {
    let first = 2 + places.count();
    let made = |id: u64| match id {
        1 => phrase(id, 16),
        _ if id < first => phrase(id, 15 + id as u32),
        _ => applied(id, Transform::Transpose { semitones: 1 }, 1, &[]),
    };
    Shape {
        nodes: (1..first + readers).map(made).collect(),
        places,
        settings: Box::new(|place| standing([(1, 2 + place)])),
        ..Shape::default()
    }
}

/// A song as one is written: `sections` sections, each placed four times, and a phrase,
/// a bass line and a drum pattern, each read through a chain of four stages by an item
/// of its own; each section stands a variation of its own in for the phrase and the bass
/// line, and every second instance one of its own for the drums.
pub(super) fn written(sections: u64) -> Shape {
    const STAGES: u64 = 4;
    let lines = 3;
    let base = move |line: u64| 1 + line * (STAGES + 1);
    let variations = 1 + lines * (STAGES + 1);
    let variation = move |place: u64, line: u64| variations + place * lines + line;
    let instances = 4 * sections;
    let made = |id: u64| match id {
        _ if id < variations => {
            let line = (id - 1) / (STAGES + 1);
            match (id - 1) % (STAGES + 1) {
                0 => phrase(id, 16 << line),
                _ => applied(id, Transform::Transpose { semitones: 1 }, id - 1, &[]),
            }
        }
        _ => {
            let line = (id - variations) % lines;
            phrase(
                id,
                (16 << line) + 16 * ((id - variations) / lines % 3) as u32,
            )
        }
    };
    let places = sections + instances;
    Shape {
        nodes: (1..variations + places * lines).map(made).collect(),
        places: Places {
            sections,
            instances,
        },
        settings: Box::new(move |place| match place < sections {
            true => standing((0..2).map(|line| (base(line), variation(place, line)))),
            false if place % 2 == 0 => standing([(base(2), variation(place, 2))]),
            false => Settings::default(),
        }),
        items: (0..lines)
            .map(|line| item(line, base(line) + STAGES))
            .collect(),
        ..Shape::default()
    }
}

/// A rhythm that `readers` stacks read, which every place but the last stands in for
/// with a reversal of a second rhythm; the last stands a third in for the second.
pub(super) fn alike_over_what_is_stood_in(places: Places, readers: u64) -> Shape {
    let made = |id: u64| match id {
        3 => applied(id, Transform::Reverse, 2, &[]),
        _ if id <= 4 => rhythm(id, 1),
        _ => applied(id, Transform::Stack, 1, &[1]),
    };
    let last = places.count() - 1;
    Shape {
        nodes: (1..=4 + readers).map(made).collect(),
        places,
        settings: Box::new(move |place| match place == last {
            true => standing([(2, 4)]),
            false => standing([(1, 3)]),
        }),
        ..Shape::default()
    }
}

/// One section standing `pairs` nodes the song does not hold in for as many others it
/// does not hold either, and `instances` instances of it, each standing one phrase in for
/// another.
pub(super) fn absent(pairs: u64, instances: u64) -> Shape {
    Shape {
        nodes: vec![phrase(1, 16), phrase(2, 16)],
        places: Places {
            sections: 1,
            instances,
        },
        settings: Box::new(move |place| match place {
            0 => standing((0..pairs).map(|at| (1_000_000 + at, 3_000_000 + at))),
            _ => standing([(1, 2)]),
        }),
        ..Shape::default()
    }
}

/// One section standing one phrase in for each of `stood_in` others, and `instances`
/// instances of it, each standing another phrase in for one of those, the next in turn:
/// every instance reads otherwise than its section.
pub(super) fn wide(stood_in: u64, instances: u64) -> Shape {
    Shape {
        nodes: (1..=stood_in + 2).map(|id| phrase(id, 16)).collect(),
        places: Places {
            sections: 1,
            instances,
        },
        settings: Box::new(move |place| match place {
            0 => standing((1..=stood_in).map(|node| (node, stood_in + 1))),
            _ => standing([(1 + (place - 1) % stood_in, stood_in + 2)]),
        }),
        ..Shape::default()
    }
}

/// [`wide`], where the last instance stands a node the song does not hold in.
pub(super) fn wide_then_absent(stood_in: u64, instances: u64) -> Shape {
    let shape = wide(stood_in, instances);
    let settings = shape.settings;
    Shape {
        settings: Box::new(move |place| match place == instances {
            true => standing([(1, 1_000_000)]),
            false => settings(place),
        }),
        ..shape
    }
}

/// One section standing a reversal in for each of `stood_in` others of the same phrase,
/// which the first instance stands another in for, so that what each reads is kept with
/// what the section changes; and `instances` instances of it, each standing a shorter
/// phrase of its own in for one that a reversal reads, so that every instance reads
/// otherwise than every other.
pub(super) fn wide_kept(stood_in: u64, instances: u64) -> Shape {
    let (read, under, other, reversed) = (stood_in + 2, stood_in + 3, stood_in + 4, stood_in + 5);
    let own = move |instance: u64| stood_in + 6 + instance;
    let made = |id: u64| match id {
        _ if id <= stood_in + 1 => applied(id, Transform::Reverse, read, &[]),
        _ if id == reversed => applied(id, Transform::Reverse, other, &[]),
        _ if id <= reversed => phrase(id, 16),
        _ => phrase(id, 8),
    };
    Shape {
        nodes: (1..=own(instances - 1)).map(made).collect(),
        places: Places {
            sections: 1,
            instances,
        },
        settings: Box::new(move |place| match place {
            0 => standing((1..=stood_in).map(|node| (node, stood_in + 1))),
            1 => standing([(read, under), (other, own(0))]),
            _ => standing([(other, own(place - 1))]),
        }),
        ..Shape::default()
    }
}

/// A phrase written with `chord` notes on each of `steps` steps, which the first place
/// stands another in for and each other place stands in for a phrase of its own, so that
/// it is walked below a stand-in in every place but the first.
pub(super) fn notes_stood_in(places: Places, steps: u32, chord: u64) -> Shape {
    let own = |place: u64| 2 + place;
    let made = |id: u64| match id {
        1 => node(
            id,
            Body::Notes {
                length_steps: steps,
                written: chords(steps, chord),
            },
        ),
        _ => phrase(id, 16),
    };
    Shape {
        nodes: (1..=own(places.count() - 1)).map(made).collect(),
        places,
        settings: Box::new(move |place| match place {
            0 => standing([(1, own(place))]),
            _ => standing([(own(place), 1)]),
        }),
        ..Shape::default()
    }
}

/// `variations` variations, each of one of `bases` phrases in turn, writing `chord`
/// notes on each of `steps` steps. Each place stands in for every base a phrase of a
/// length of its own, so that every variation reads otherwise in every place.
pub(super) fn varied_everywhere(
    places: Places,
    bases: u64,
    variations: u64,
    steps: u32,
    chord: u64,
) -> Shape {
    let own = move |place: u64| 1 + bases + place;
    let first = own(places.count());
    let made = move |id: u64| match id {
        _ if id <= bases => phrase(id, MAX_LITERAL_STEPS),
        _ if id < first => phrase(id, MAX_LITERAL_STEPS + bases as u32 - id as u32),
        _ => {
            let base = node_id(1 + (id - first) % bases);
            let changes = chords(steps, chord);
            node(id, Body::Variation { base, changes })
        }
    };
    Shape {
        nodes: (1..first + variations).map(made).collect(),
        places,
        settings: Box::new(move |place| standing((1..=bases).map(|base| (base, own(place))))),
        ..Shape::default()
    }
}

/// `chord` notes on each of `steps` steps.
fn chords(steps: u32, chord: u64) -> Written {
    let notes: Vec<Note> = (0..chord)
        .map(|degree| Note::degree(degree as i16))
        .collect();
    (0..steps).map(|step| (step, &notes[..])).collect()
}

/// A curve that a modulation's curve reads, which a section stands in for with a
/// reversal of `below` reversals more of another curve; an instance of the section
/// stands a curve in for that reversal, so that it may read otherwise, and nothing it
/// stands on does.
pub(super) fn stood_on_apart(below: u64) -> Shape {
    let (read, under) = (1, 2);
    let stand_in = 3 + below;
    let (instead, reading, beat, shifted) =
        (stand_in + 1, stand_in + 2, stand_in + 3, stand_in + 4);
    let made = |id: u64| match id {
        _ if id == read || id == under || id == instead => curve(id, 16),
        _ if id <= stand_in => applied(id, Transform::Reverse, id - 1, &[]),
        _ if id == reading => applied(id, Transform::Reverse, read, &[]),
        _ if id == beat => rhythm(id, 4),
        _ => applied(id, Transform::Shift { steps: 0 }, beat, &[]),
    };
    Shape {
        nodes: (1..=shifted).map(made).collect(),
        places: Places {
            sections: 1,
            instances: 1,
        },
        settings: Box::new(move |place| match place {
            0 => standing([(read, stand_in)]),
            _ => standing([(stand_in, instead)]),
        }),
        modulations: vec![moving(shifted, reading)],
        ..Shape::default()
    }
}

/// What a modulation moves in a song of [`StoodIn`]'s shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Moved {
    /// Nothing: the song has no modulation.
    Nothing,
    /// A shift of a curve, by another curve: nothing a place stands in for is read on the
    /// way.
    Apart,
    /// A shift of a rhythm, by the curve of the first reader, so that what each place
    /// stands in for is read by the curve of a modulation, and each place is followed for
    /// a modulation that comes round there.
    Through,
}

/// A node that `readers` nodes read with each of their `inputs`, a stack of it with
/// itself, and that each place stands in for through a chain of `links` stand-ins.
///
/// With `own`, each place's chain is its own and ends on a node of its own, so that no
/// two places read alike; without, every place holds the one chain. With
/// `instances_too`, instances hold chains as sections do; without, only sections hold
/// them, and an instance reads as its section does. With [`Moved::Through`], what is
/// stood in for and every node of the chains is a curve, and each reader joins its
/// inputs end to end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StoodIn {
    pub(super) places: Places,
    pub(super) links: u64,
    pub(super) readers: u64,
    pub(super) inputs: u64,
    pub(super) own: bool,
    pub(super) instances_too: bool,
    pub(super) moved: Moved,
}

impl StoodIn {
    /// The places that hold a chain: every section, and every instance too when they
    /// hold their own.
    fn holding(self) -> u64 {
        match self.instances_too {
            true => self.places.count(),
            false => self.places.sections,
        }
    }

    /// Where among the nodes of the chains a place's chain starts. Instances' chains
    /// start past the last node of any section's, so that what an instance stands in
    /// for of its own does not lead into its section's chain.
    fn start(self, place: u64) -> u64 {
        match (self.own, place < self.places.sections) {
            (false, _) => 0,
            (true, true) => place,
            (true, false) => place + self.links - 1,
        }
    }

    /// The nodes of the chains, each a stand-in.
    fn chained(self) -> u64 {
        match self.own {
            false => self.links,
            true => self.start(self.holding().max(1) - 1) + self.links,
        }
    }

    pub(super) fn shape(self) -> Shape {
        let through = self.moved == Moved::Through;
        let read = 1;
        let chained = |at: u64| 2 + at;
        let first_reader = chained(self.chained());
        let made = |id: u64| match through {
            true => curve(id, 16),
            false => rhythm(id, 1 + id as usize % 4),
        };
        let mut nodes: Vec<Node> = (read..first_reader).map(made).collect();
        let sides = vec![read; self.inputs as usize - 1];
        let combine = match through {
            true => Transform::Concat,
            false => Transform::Stack,
        };
        let readers = first_reader..first_reader + self.readers;
        nodes.extend(readers.map(|id| applied(id, combine.clone(), read, &sides)));
        let next = first_reader + self.readers;
        let shift = Transform::Shift { steps: 0 };
        let modulations = match self.moved {
            Moved::Nothing => Vec::new(),
            Moved::Apart => {
                nodes.push(curve(next, 16));
                nodes.push(applied(next + 1, shift, next, &[]));
                nodes.push(curve(next + 2, 16));
                vec![moving(next + 1, next + 2)]
            }
            Moved::Through => {
                nodes.push(rhythm(next, 4));
                nodes.push(applied(next + 1, shift, next, &[]));
                vec![moving(next + 1, first_reader)]
            }
        };
        let holding = self.holding();
        let settings = Box::new(move |place: u64| match place < holding {
            false => Settings::default(),
            true => {
                let link = |at: u64| match at {
                    0 => read,
                    _ => chained(self.start(place) + at - 1),
                };
                standing((0..self.links).map(|at| (link(at), link(at + 1))))
            }
        });
        Shape {
            nodes,
            places: self.places,
            settings,
            modulations,
            ..Shape::default()
        }
    }
}

/// A song of these nodes, laid out in `places`, each holding `settings` of its place
/// among them all. Its one lane plays `items` on the song's own sheet, which is as long as
/// they are, or on the last instance's when `on_last` is said; and `modulations` move
/// what they name.
pub(super) struct Shape {
    nodes: Vec<Node>,
    places: Places,
    settings: Box<dyn Fn(u64) -> Settings>,
    items: Vec<Item>,
    on_last: bool,
    modulations: Vec<Modulation>,
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            places: Places {
                sections: 0,
                instances: 0,
            },
            settings: Box::new(|_| Settings::default()),
            items: Vec::new(),
            on_last: false,
            modulations: Vec::new(),
        }
    }
}

impl Shape {
    /// The song, whole or refused, with the work checking it counted.
    pub(super) fn counted(self) -> (Result<Project, Refused>, Tally) {
        let mut tally = Tally::default();
        (self.parts().checked(&mut tally), tally)
    }

    /// The parts of the song side by side, not yet checked.
    fn parts(self) -> Project {
        let Self {
            nodes,
            places,
            settings,
            items,
            on_last,
            modulations,
        } = self;
        let Places {
            sections,
            instances,
        } = places;
        let section = |index: u64| Section {
            settings: settings(index),
            ..Section::new(
                SectionId::new(1 + index).unwrap(),
                SectionName::new(&format!("S{index}")).unwrap(),
                16,
            )
        };
        let instance = |index: u64| Instance {
            settings: settings(sections + index),
            ..Instance::new(
                InstanceId::new(1 + index).unwrap(),
                SectionId::new(1 + index % sections).unwrap(),
                16 * index as u32,
            )
        };
        let mut placed: Vec<_> = (0..instances).map(instance).collect();
        let ends = items.iter().map(|item| item.end().max(0) as usize);
        let steps = ends.max().unwrap_or(0);
        let items = Sheet::new(items).unwrap();
        let (song_sheet, steps) = match placed.last_mut() {
            Some(last) if on_last => {
                last.sheet = items;
                (Sheet::default(), 0)
            }
            _ => (items, steps),
        };
        let bars = (instances as usize).max(steps.div_ceil(16)).max(1);
        let lane = Lane::new(LANE, LaneName::new("Lane").unwrap(), RACK);
        let sections = (0..sections).map(section).collect();
        let arrangement = Arrangement::new(vec![lane], song_sheet, sections, placed);
        let mut mixer = Mixer::default();
        let synth = Rack::playing(RACK, name!("Synth"), Instrument::default_synth());
        mixer.apply(mixer::Edit::AddRack(synth)).unwrap();
        let mut modulated = Modulations::default();
        for modulation in modulations {
            modulated.apply(modulation::Edit::Add(modulation)).unwrap();
        }
        let song = Song {
            bars: BarCount::new(bars).unwrap(),
            ..Song::titled(name!("Shape"))
        };
        Project {
            song,
            nodes: Nodes::new(nodes).unwrap(),
            mixer,
            arrangement: arrangement.unwrap(),
            modulations: modulated,
            macros: Macros::default(),
        }
    }
}

fn node_id(id: u64) -> NodeId {
    NodeId::new(id).unwrap()
}

fn node(id: u64, body: Body) -> Node {
    let name = NodeName::new(&format!("N{id}")).unwrap();
    Node::new(node_id(id), Some(name), body).unwrap()
}

fn rhythm(id: u64, length: usize) -> Node {
    node(
        id,
        Body::Rhythm {
            steps: vec![true; length],
        },
    )
}

fn phrase(id: u64, length_steps: u32) -> Node {
    let written = Default::default();
    node(
        id,
        Body::Notes {
            length_steps,
            written,
        },
    )
}

fn curve(id: u64, period: u32) -> Node {
    let point = Point {
        step: 0,
        value: 0.5,
    };
    let body = Body::Values {
        unit: ValueUnit::Normalized,
        period,
        mode: ValueMode::Hold,
        points: vec![point],
    };
    node(id, body)
}

fn applied(id: u64, transform: Transform, main: u64, sides: &[u64]) -> Node {
    node(
        id,
        Body::Apply {
            transform,
            bypassed: false,
            main: node_id(main),
            sides: sides.iter().copied().map(node_id).collect(),
        },
    )
}

/// An item a step long at its own step, playing a node.
fn item(index: u64, node: u64) -> Item {
    let played = What::Play(Play::of(node_id(node)));
    let id = ItemId::new(1 + index).unwrap();
    Item::new(id, LANE, index as i32, 1, played).unwrap()
}

/// A modulation shifting one node by the curve of another.
fn moving(shifted: u64, by: u64) -> Modulation {
    Modulation {
        id: id!(ModulationId(1)),
        name: name!("Move"),
        target: Target::Param(Address::Node {
            node: node_id(shifted),
            param: NodeParam::ShiftSteps,
        }),
        node: node_id(by),
    }
}

/// Settings standing the second node of each pair in for the first.
fn standing(pairs: impl IntoIterator<Item = (u64, u64)>) -> Settings {
    let pair = |(node, stand_in)| StandIn::new(node_id(node), node_id(stand_in)).unwrap();
    Settings {
        stand_ins: pairs.into_iter().map(pair).collect(),
        ..Settings::default()
    }
}
