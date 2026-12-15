//! Songs of a shape, made at a size. A file's reader is given the largest of each that a
//! project holds, and opening one is timed at a size and at four times it, so each shape
//! says what grows with its size.
//!
//! Every shape plays on one lane of [`RACK`], and its places are sections and instances
//! as [`Places`] lays them out. Each node is named, so that it is kept though nothing
//! reads it.

use crate::RACK;
use cadence_id::{id, InstanceId, ItemId, LaneId, NodeId, SectionId};
use cadence_model::address::{Address, Target};
use cadence_model::arrangement::context::VoiceParam;
use cadence_model::arrangement::item::{Item, Play, What};
use cadence_model::arrangement::lane::Lane;
use cadence_model::arrangement::param::ContextParam;
use cadence_model::arrangement::section::{Instance, Section, SectionName, Settings, StandIn};
use cadence_model::arrangement::sheet::Sheet;
use cadence_model::arrangement::{Arrangement, Limit};
use cadence_model::macros::Macros;
use cadence_model::material::kind::ValueUnit;
use cadence_model::material::node::{Body, Node, NodeName};
use cadence_model::material::nodes::{Nodes, MAX_DEPTH, MAX_NODES};
use cadence_model::material::transform::{NodeParam, Transform, MAX_COMBINE_INPUTS};
use cadence_model::modulation::{self, Modulation, Modulations};
use cadence_model::project::Project;
use cadence_model::song::Song;
use cadence_music::curve::{Point, ValueMode};
use cadence_music::tempo::BarCount;
use cadence_notation::name;
use cadence_sound::instrument::Instrument;
use cadence_sound::mixer::{self, Mixer, Rack};

/// The one lane every shape plays on.
const LANE: LaneId = id!(LaneId(1));

/// The longest a node may be below what reads it: a chain of nodes each reading the one
/// before, read by an item, is no deeper than this.
const DEEP: u64 = MAX_DEPTH as u64 - 1;

/// The most nodes a song holds.
const MOST_NODES: u64 = MAX_NODES as u64;

/// Where a song's settings are held: so many sections, and so many instances placed one
/// after another a bar each, the instance at place `i` among them of section
/// `i % sections`. Each place is counted among them all: every section, then every
/// instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Places {
    pub sections: u64,
    pub instances: u64,
}

impl Places {
    /// As many sections and instances as an arrangement holds.
    pub const MOST: Self = Self::quartered(Limit::Instances.most() as u64);

    /// `instances` instances, and a section for every four of them.
    pub const fn quartered(instances: u64) -> Self {
        Self {
            sections: instances / 4,
            instances,
        }
    }

    /// How many places there are, sections and instances alike.
    pub const fn count(self) -> u64 {
        self.sections + self.instances
    }
}

/// Each place stands a rhythm of its own in for another of its own: two rhythms for
/// each place.
pub fn stand_in_each(places: Places) -> Project {
    Shape {
        nodes: (1..=2 * places.count()).map(|id| rhythm(id, 1)).collect(),
        places,
        settings: Box::new(|place| standing([(1 + 2 * place, 2 + 2 * place)])),
        ..Shape::default()
    }
    .project()
}

/// `chains` chains of a phrase transposed again and again, each as deep as a node may be
/// below what reads it. Each place stands in for the roots of `each` chains of the first
/// half with the roots of as many of the second, different ones in turn.
pub fn deep_chains_stood_in(places: Places, chains: u64, each: u64) -> Project {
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
    .project()
}

/// `each` rhythms, read sixteen at a time by as many stacks, and sixteen rhythms more;
/// each place stands one of the sixteen in for every one of the first, a different
/// one for each in turn and otherwise in each place, so that no two of any sixteen places
/// in a row read alike.
pub fn many_stood_in(places: Places, each: u64) -> Project {
    const OTHERS: u64 = 16;
    let inputs = MAX_COMBINE_INPUTS as u64;
    let made = |id: u64| match id {
        _ if id <= each + OTHERS => rhythm(id, 1 + id as usize % 4),
        _ => {
            let first = |offset: u64| 1 + (id * inputs + offset) % each;
            let sides: Vec<_> = (1..inputs).map(first).collect();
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
    .project()
}

/// `nodes` nodes: seventeen rhythms, each as long as its identity, and the rest each
/// reversing the first, which each place stands in for with one of the other sixteen in
/// turn.
pub fn one_stood_in_everywhere(nodes: u64, places: Places) -> Project {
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
    .project()
}

/// `nodes` nodes, all but the first transposing it, and each place holding the
/// transposition of `each` of them, different ones in turn.
pub fn pins_on_nodes(nodes: u64, places: Places, each: u64) -> Project {
    let transposed = nodes - 1;
    let made = |id: u64| match id {
        1 => phrase(id, 16),
        _ => applied(id, Transform::Transpose { semitones: 0 }, 1, &[]),
    };
    Shape {
        nodes: (1..=nodes).map(made).collect(),
        places,
        settings: Box::new(move |place| {
            pinning((0..each).map(|held| Address::Node {
                node: node_id(2 + (place * each + held) % transposed),
                param: NodeParam::Transpose,
            }))
        }),
        ..Shape::default()
    }
    .project()
}

/// `items` items, a step each, playing one phrase, written on the last instance's sheet
/// so that none is found before all the rest; each place holds the transposition of
/// `each` of them, different ones in turn.
pub fn pins_on_items(items: u64, places: Places, each: u64) -> Project {
    let item = |index: u64| {
        let played = What::Play(Play::of(node_id(1)));
        let id = ItemId::new(1 + index).expect("items are numbered from one");
        Item::new(id, LANE, index as i32, 1, played).expect("an item of a step")
    };
    Shape {
        nodes: vec![phrase(1, 16)],
        places,
        settings: Box::new(move |place| {
            pinning((0..each).map(|held| {
                let item = ItemId::new(1 + (place * each + held) % items);
                let item = item.expect("items are numbered from one");
                let param = VoiceParam::Transpose;
                Address::Arrangement(ContextParam::Item { item, param })
            }))
        }),
        items: (0..items).map(item).collect(),
        on_last: true,
        ..Shape::default()
    }
    .project()
}

/// Layers of a phrase `wide` nodes wide, as deep as a node may be below what reads it,
/// each node stacking eight of the layer below, and `items` items a step each on the
/// song's sheet, each playing one of the top layer. One section is placed `instances`
/// times.
pub fn layers_deep(wide: u64, items: u64, instances: u64) -> Project {
    const SIDES: u64 = 8;
    let made = |index: u64| {
        let (layer, place, id) = (index / wide, index % wide, 1 + index);
        let below = |offset: u64| 1 + (layer - 1) * wide + (place + offset) % wide;
        match layer {
            0 => phrase(id, 16),
            _ => {
                let sides: Vec<_> = (1..=SIDES).map(below).collect();
                applied(id, Transform::Stack, below(0), &sides)
            }
        }
    };
    let top = 1 + (DEEP - 1) * wide;
    let item = |index: u64| {
        let played = What::Play(Play::of(node_id(top + index % wide)));
        let id = ItemId::new(1 + index).expect("items are numbered from one");
        Item::new(id, LANE, index as i32, 1, played).expect("an item of a step")
    };
    Shape {
        nodes: (0..DEEP * wide).map(made).collect(),
        places: Places {
            sections: 1,
            instances,
        },
        items: (0..items).map(item).collect(),
        ..Shape::default()
    }
    .project()
}

/// What a modulation moves in a song of [`StoodIn`]'s shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moved {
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
pub struct StoodIn {
    pub places: Places,
    pub links: u64,
    pub readers: u64,
    pub inputs: u64,
    pub own: bool,
    pub instances_too: bool,
    pub moved: Moved,
}

impl StoodIn {
    /// As many places as an arrangement holds, each standing in for the one node through
    /// one chain as long as a chain of stand-ins may be, and as many stacks as there is
    /// room for each reading it with as many inputs as a stack takes.
    pub fn chain(moved: Moved) -> Self {
        let held = Self {
            places: Places::MOST,
            links: MAX_DEPTH as u64,
            readers: 0,
            inputs: MAX_COMBINE_INPUTS as u64,
            own: false,
            instances_too: true,
            moved,
        };
        Self {
            readers: MOST_NODES - held.others(),
            ..held
        }
    }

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

    /// The nodes of the song besides its readers.
    fn others(self) -> u64 {
        let moved = match self.moved {
            Moved::Nothing => 0,
            Moved::Apart => 3,
            Moved::Through => 2,
        };
        1 + self.chained() + moved
    }

    /// The song.
    pub fn project(self) -> Project {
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
        let combine = || match through {
            true => Transform::Concat,
            false => Transform::Stack,
        };
        let readers = first_reader..first_reader + self.readers;
        nodes.extend(readers.map(|id| applied(id, combine(), read, &sides)));
        let next = first_reader + self.readers;
        let shift = Transform::Shift { steps: 0 };
        let moving = |shifted: u64, by: u64| Modulation {
            id: id!(ModulationId(1)),
            name: name!("Move"),
            target: Target::Param(Address::Node {
                node: node_id(shifted),
                param: NodeParam::ShiftSteps,
            }),
            node: node_id(by),
        };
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
        .project()
    }
}

/// A song of these nodes, laid out in `places`, each holding `settings` of its place
/// among them all. Its one lane plays `items` on the song's own sheet, which is as long as
/// they are, or on the last instance's when `on_last` is said; and `modulations` move
/// what they name.
struct Shape {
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
    fn project(self) -> Project {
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
                SectionId::new(1 + index).expect("sections are numbered from one"),
                SectionName::new(&format!("S{index}")).expect("a section's name"),
                16,
            )
        };
        let instance = |index: u64| Instance {
            settings: settings(sections + index),
            ..Instance::new(
                InstanceId::new(1 + index).expect("instances are numbered from one"),
                SectionId::new(1 + index % sections).expect("sections are numbered from one"),
                16 * index as u32,
            )
        };
        let mut placed: Vec<_> = (0..instances).map(instance).collect();
        let ends = items.iter().map(|item| item.end().max(0) as usize);
        let steps = ends.max().unwrap_or(0);
        let items = Sheet::new(items).expect("items one after another");
        let (song_sheet, steps) = match placed.last_mut() {
            Some(last) if on_last => {
                last.sheet = items;
                (Sheet::default(), 0)
            }
            _ => (items, steps),
        };
        let bars = (instances as usize).max(steps.div_ceil(16)).max(1);
        let lane = Lane::new(LANE, name!("Lane"), RACK);
        let sections = (0..sections).map(section).collect();
        let arrangement = Arrangement::new(vec![lane], song_sheet, sections, placed);
        let mut mixer = Mixer::default();
        let synth = Rack::playing(RACK, name!("Synth"), Instrument::default_synth());
        mixer
            .apply(mixer::Edit::AddRack(synth))
            .expect("one rack in a mixer");
        let mut modulated = Modulations::default();
        for modulation in modulations {
            let added = modulated.apply(modulation::Edit::Add(modulation));
            added.expect("a modulation of a node there is");
        }
        let song = Song {
            bars: BarCount::new(bars).expect("as many bars as a song holds"),
            ..Song::titled(name!("Shape"))
        };
        Project::new(
            song,
            Nodes::new(nodes).expect("nodes that make a graph"),
            mixer,
            arrangement.expect("an arrangement of these places"),
            modulated,
            Macros::default(),
        )
        .expect("a song of its shape")
    }
}

fn node_id(id: u64) -> NodeId {
    NodeId::new(id).expect("nodes are numbered from one")
}

fn node(id: u64, body: Body) -> Node {
    let name = NodeName::new(&format!("N{id}")).expect("a node's name");
    Node::new(node_id(id), Some(name), body).expect("a node of its body")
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

/// Settings standing the second node of each pair in for the first.
fn standing(pairs: impl IntoIterator<Item = (u64, u64)>) -> Settings {
    let pair = |(node, stand_in)| StandIn::new(node_id(node), node_id(stand_in));
    let pairs = pairs.into_iter().map(pair);
    Settings {
        stand_ins: pairs
            .map(|pair| pair.expect("a node stood in for by another"))
            .collect(),
        ..Settings::default()
    }
}

/// Settings holding each of these parameters at no transposition.
fn pinning(addresses: impl IntoIterator<Item = Address>) -> Settings {
    Settings {
        pins: addresses
            .into_iter()
            .map(|address| (address, 0.0))
            .collect(),
        ..Settings::default()
    }
}
