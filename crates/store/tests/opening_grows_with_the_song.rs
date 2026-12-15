//! Opening a song takes time in proportion to what it holds. Of each shape, a song twice
//! as large opens in less than three times as long as one half its size: not in four
//! times as long, as it would were one part of it compared with every other. Each time
//! is the best of three openings of one file, so a pause of the machine is not taken
//! for the cost of the song.

use cadence_id::{InstanceId, ItemId, LaneId, NodeId, RackId, SectionId};
use cadence_model::address::Address;
use cadence_model::arrangement::context::VoiceParam;
use cadence_model::arrangement::item::{Item, Play, What};
use cadence_model::arrangement::lane::Lane;
use cadence_model::arrangement::param::ContextParam;
use cadence_model::arrangement::section::{Instance, Section, SectionName, Settings, StandIn};
use cadence_model::arrangement::sheet::Sheet;
use cadence_model::arrangement::Arrangement;
use cadence_model::macros::Macros;
use cadence_model::material::node::{Body, Node, NodeName};
use cadence_model::material::nodes::{Nodes, MAX_DEPTH};
use cadence_model::material::transform::{NodeParam, Transform};
use cadence_model::modulation::Modulations;
use cadence_model::project::Project;
use cadence_model::song::Song;
use cadence_model::store::SongStore;
use cadence_music::tempo::BarCount;
use cadence_notation::name;
use cadence_sound::instrument::Instrument;
use cadence_sound::mixer::{self, Mixer, Rack};
use cadence_store::Disk;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const RACK: RackId = cadence_id::id!(RackId(1));
const LANE: LaneId = cadence_id::id!(LaneId(1));

/// About how long the smaller song of a shape is opened for, again and again, so that
/// the time it takes is far longer than the clock's grain and the machine's pauses.
const MEASURED: Duration = Duration::from_millis(300);

/// A song kept in a file of its own.
struct Kept {
    project: Project,
    path: PathBuf,
    _folder: TempDir,
}

impl Kept {
    fn new(project: Project) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("song.json");
        Disk::default().save(&path, &project).unwrap();
        Self {
            project,
            path,
            _folder: folder,
        }
    }

    /// How long opening the song `times` times in a row takes, at best of three.
    fn opening(&self, times: u32) -> Duration {
        let disk = Disk::default();
        let open = || {
            let started = Instant::now();
            for _ in 0..times {
                let kept = disk.open(&self.path).unwrap();
                assert_eq!(kept.project.nodes().len(), self.project.nodes().len());
            }
            started.elapsed()
        };
        (0..3).map(|_| open()).min().unwrap()
    }
}

/// Held while a song is opened against the clock, so that no two shapes are measured
/// at once.
static MEASURING: Mutex<()> = Mutex::new(());

/// That a song of a shape at twice the size `n` opens in less than three times as long.
fn grows_in_proportion(n: u64, shape: impl Fn(u64) -> Project) {
    let (half, whole) = (Kept::new(shape(n)), Kept::new(shape(2 * n)));
    let _measuring = MEASURING.lock().unwrap_or_else(PoisonError::into_inner);
    let once = half.opening(1);
    let times = (MEASURED.as_secs_f64() / once.as_secs_f64()).ceil() as u32;
    let (half, whole) = (half.opening(times), whole.opening(times));
    assert!(
        whole < 3 * half,
        "{n}: {half:?}, {}: {whole:?}, opened {times} times",
        2 * n
    );
}

fn node(id: u64, body: Body) -> Node {
    let name = NodeName::new(&format!("N{id}")).unwrap();
    Node::new(NodeId::new(id).unwrap(), Some(name), body).unwrap()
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

fn applied(id: u64, transform: Transform, main: u64, sides: &[u64]) -> Node {
    let id_of = |id: u64| NodeId::new(id).unwrap();
    node(
        id,
        Body::Apply {
            transform,
            bypassed: false,
            main: id_of(main),
            sides: sides.iter().copied().map(id_of).collect(),
        },
    )
}

/// A song of these nodes, of `instances` instances a bar each one after another, of
/// `sections` sections in turn, whose settings are `settings` of their places among them
/// all: every section, then every instance. Its one lane has `items` on the song's own
/// sheet, or on the last instance's when `on_last` is said.
struct Shape<S> {
    nodes: Vec<Node>,
    sections: u64,
    instances: u64,
    settings: S,
    items: Vec<Item>,
    on_last: bool,
}

impl<S: Fn(u64) -> Settings> Shape<S> {
    fn song(self) -> Project {
        let Self {
            nodes,
            sections,
            instances,
            settings,
            items,
            on_last,
        } = self;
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
        let mut instances: Vec<_> = (0..instances).map(instance).collect();
        let items = Sheet::new(items).unwrap();
        let (song_sheet, last) = match instances.last_mut() {
            Some(last) if on_last => (Sheet::default(), &mut last.sheet),
            _ => (items.clone(), &mut Sheet::default()),
        };
        if on_last {
            *last = items;
        }
        let bars = instances.len().max(1);
        let lane = Lane::new(LANE, name!("Lane"), RACK);
        let sections = (0..sections).map(section).collect();
        let arrangement = Arrangement::new(vec![lane], song_sheet, sections, instances);
        let mut mixer = Mixer::default();
        let synth = Rack::playing(RACK, name!("Synth"), Instrument::default_synth());
        mixer.apply(mixer::Edit::AddRack(synth)).unwrap();
        let song = Song {
            bars: BarCount::new(bars).unwrap(),
            ..Song::titled(name!("Shape"))
        };
        Project::new(
            song,
            Nodes::new(nodes).unwrap(),
            mixer,
            arrangement.unwrap(),
            Modulations::default(),
            Macros::default(),
        )
        .unwrap()
    }
}

/// Settings standing each node of a pair in for the other.
fn standing(pairs: impl IntoIterator<Item = (u64, u64)>) -> Settings {
    let id = |id: u64| NodeId::new(id).unwrap();
    let pairs = pairs
        .into_iter()
        .map(|(node, stand_in)| StandIn::new(id(node), id(stand_in)).unwrap());
    Settings {
        stand_ins: pairs.collect(),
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

#[test]
fn a_song_with_twice_the_sections_and_instances_each_with_a_stand_in_opens_in_proportion() {
    grows_in_proportion(512, |n| {
        let (sections, instances) = (n / 4, n);
        let parts = sections + instances;
        Shape {
            nodes: (1..=2 * parts).map(|id| rhythm(id, 1)).collect(),
            sections,
            instances,
            settings: |index| standing([(1 + 2 * index, 2 + 2 * index)]),
            items: Vec::new(),
            on_last: false,
        }
        .song()
    });
}

#[test]
fn a_song_with_twice_the_deep_chains_stood_in_at_their_roots_opens_in_proportion() {
    // Chains of a phrase transposed again and again, as deep as a chain may be below
    // what reads it. Each section and instance stands in for the roots of four chains of
    // the first half with roots of the second.
    const DEEP: u64 = MAX_DEPTH as u64 - 1;
    const HELD: u64 = 4;
    grows_in_proportion(512, |n| {
        let chains = n / 8;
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
            sections: n / 4,
            instances: n,
            settings: |index| {
                let chain = |held: u64| (index + held) % half;
                standing((0..HELD).map(|held| (root(chain(held)), root(half + chain(held)))))
            },
            items: Vec::new(),
            on_last: false,
        }
        .song()
    });
}

#[test]
fn a_song_with_twice_the_nodes_reading_one_stood_in_everywhere_opens_in_proportion() {
    // One rhythm every other node reverses, and sixteen of other lengths to stand in for
    // it, a different one in turn in each section and instance.
    const OTHERS: u64 = 16;
    grows_in_proportion(2048, |n| {
        let made = |id: u64| match id {
            1..=OTHERS => rhythm(id, id as usize),
            _ => applied(id, Transform::Reverse, 1, &[]),
        };
        Shape {
            nodes: (1..=n).map(made).collect(),
            sections: 32,
            instances: 128,
            settings: |index| standing([(1, 2 + index % (OTHERS - 1))]),
            items: Vec::new(),
            on_last: false,
        }
        .song()
    });
}

#[test]
fn a_song_with_twice_the_pins_on_twice_the_nodes_opens_in_proportion() {
    const HELD: u64 = 32;
    grows_in_proportion(512, |n| {
        let transposed = 4 * n - 1;
        let made = |id: u64| match id {
            1 => phrase(id, 16),
            _ => applied(id, Transform::Transpose { semitones: 0 }, 1, &[]),
        };
        let held = move |index: u64| {
            let node = |held: u64| NodeId::new(2 + (index * HELD + held) % transposed);
            let param = NodeParam::Transpose;
            pinning((0..HELD).map(|held| Address::Node {
                node: node(held).unwrap(),
                param,
            }))
        };
        Shape {
            nodes: (1..=transposed + 1).map(made).collect(),
            sections: n / 4,
            instances: n,
            settings: held,
            items: Vec::new(),
            on_last: false,
        }
        .song()
    });
}

#[test]
fn a_song_with_twice_the_pins_on_twice_the_items_opens_in_proportion() {
    // The items are on the last sheet there is, so none is found before all the rest.
    const HELD: u64 = 32;
    grows_in_proportion(512, |n| {
        let items = 4 * n;
        let item = |index: u64| {
            let played = What::Play(Play::of(NodeId::new(1).unwrap()));
            let id = ItemId::new(1 + index).unwrap();
            Item::new(id, LANE, index as i32, 1, played).unwrap()
        };
        let held = move |index: u64| {
            pinning((0..HELD).map(|held| {
                let item = ItemId::new(1 + (index * HELD + held) % items).unwrap();
                let param = VoiceParam::Transpose;
                Address::Arrangement(ContextParam::Item { item, param })
            }))
        };
        Shape {
            nodes: vec![phrase(1, 16)],
            sections: n / 4,
            instances: n,
            settings: held,
            items: (0..items).map(item).collect(),
            on_last: true,
        }
        .song()
    });
}

#[test]
fn a_song_with_twice_the_items_playing_nodes_layers_deep_opens_in_proportion() {
    // Layers of a phrase, each node stacking eight of the layer below, as deep as a chain
    // may be below what reads it, and every item playing one of the top layer.
    const SIDES: u64 = 8;
    const DEEP: u64 = MAX_DEPTH as u64 - 1;
    grows_in_proportion(2048, |n| {
        let wide = n / 32;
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
            let played = What::Play(Play::of(NodeId::new(top + index % wide).unwrap()));
            let id = ItemId::new(1 + index).unwrap();
            Item::new(id, LANE, index as i32, 1, played).unwrap()
        };
        Shape {
            nodes: (0..DEEP * wide).map(made).collect(),
            sections: 1,
            instances: n / 16,
            settings: |_| Settings::default(),
            items: (0..n).map(item).collect(),
            on_last: false,
        }
        .song()
    });
}
