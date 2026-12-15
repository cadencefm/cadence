//! Opening a song takes time in proportion to what it holds, times at most a logarithm.
//! Of each shape, a song four times as large opens in at most eight times as long as the
//! smaller: not in sixteen times as long, as it would were one part of it walked once
//! for each of another. Where a shape grows two things at once, what it holds is what
//! `cadence-model`'s limits say a song is checked in proportion to: each section's and
//! instance's stand-ins, and the nodes that read what they stand in for, each with its
//! inputs.
//!
//! The smaller song is opened again and again until the openings take far longer than
//! the clock's grain, and the larger as many times. Each is timed so three times over and
//! the least time is taken, so that a pause of the machine is not taken for the cost of
//! the song; and no two shapes are made or opened at once.

use cadence_model::project::Project;
use cadence_model::store::SongStore;
use cadence_store::Disk;
use cadence_testkit::shapes::{self, Moved, Places, StoodIn};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// About how long the smaller song of a shape is opened for, again and again.
const MEASURED: Duration = Duration::from_millis(40);

/// How many times each song is timed, the least time being taken.
const TIMED: usize = 3;

/// A song kept in a file of its own.
struct Kept {
    nodes: usize,
    path: PathBuf,
    _folder: TempDir,
}

impl Kept {
    fn new(project: &Project) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("song.json");
        Disk::default().save(&path, project).unwrap();
        Self {
            nodes: project.nodes().len(),
            path,
            _folder: folder,
        }
    }

    /// How long opening the song `times` times in a row takes, at the least of
    /// [`TIMED`].
    fn opening(&self, times: u32) -> Duration {
        let disk = Disk::default();
        let open = || {
            let started = Instant::now();
            for _ in 0..times {
                let kept = disk.open(&self.path).unwrap();
                assert_eq!(kept.project.nodes().len(), self.nodes);
            }
            started.elapsed()
        };
        (0..TIMED).map(|_| open()).min().unwrap()
    }
}

/// Held while songs are made and opened against the clock, so that no two shapes are
/// at once.
static MEASURING: Mutex<()> = Mutex::new(());

/// That a song of a shape made four times as large, `shape(4)`, opens in at most eight
/// times as long as `shape(1)`.
fn grows_in_proportion(shape: impl Fn(u64) -> Project) {
    let _measuring = MEASURING.lock().unwrap_or_else(PoisonError::into_inner);
    let (smaller, larger) = (Kept::new(&shape(1)), Kept::new(&shape(4)));
    let once = smaller.opening(1);
    let times = (MEASURED.as_secs_f64() / once.as_secs_f64()).ceil() as u32;
    let (smaller, larger) = (smaller.opening(times), larger.opening(times));
    assert!(
        larger <= 8 * smaller,
        "{smaller:?}, then four times as large {larger:?}, opened {times} times"
    );
}

#[test]
fn four_times_the_sections_and_instances_each_with_a_stand_in_open_in_proportion() {
    grows_in_proportion(|n| shapes::stand_in_each(Places::quartered(256 * n)));
}

#[test]
fn four_times_the_deep_chains_stood_in_at_their_roots_open_in_proportion() {
    // Each section and instance stands in for the roots of four chains, among a chain
    // for each eight instances.
    grows_in_proportion(|n| {
        let places = Places::quartered(256 * n);
        shapes::deep_chains_stood_in(places, places.instances / 8, 4)
    });
}

#[test]
fn four_times_the_stand_ins_in_each_place_for_what_four_times_the_nodes_read_open_in_proportion() {
    let places = Places {
        sections: 4,
        instances: 12,
    };
    grows_in_proportion(|n| shapes::many_stood_in(places, 510 * n));
}

#[test]
fn four_times_the_nodes_reading_one_stood_in_everywhere_open_in_proportion() {
    let places = Places {
        sections: 32,
        instances: 128,
    };
    grows_in_proportion(|n| shapes::one_stood_in_everywhere(1024 * n, places));
}

#[test]
fn four_times_the_pins_on_four_times_the_nodes_open_in_proportion() {
    grows_in_proportion(|n| shapes::pins_on_nodes(1024 * n, Places::quartered(256 * n), 32));
}

#[test]
fn four_times_the_pins_on_four_times_the_items_open_in_proportion() {
    grows_in_proportion(|n| shapes::pins_on_items(1024 * n, Places::quartered(256 * n), 32));
}

#[test]
fn four_times_the_items_playing_nodes_layers_deep_open_in_proportion() {
    grows_in_proportion(|n| shapes::layers_deep(16 * n, 512 * n, 32 * n));
}

/// Places each standing in a chain of their own for what the readers read.
const OWN: StoodIn = StoodIn {
    places: Places::quartered(64),
    links: 8,
    readers: 256,
    inputs: 4,
    own: true,
    instances_too: true,
    moved: Moved::Nothing,
};

#[test]
fn twice_the_places_each_with_a_chain_twice_as_long_open_in_proportion() {
    grows_in_proportion(|n| {
        let twice = n.isqrt();
        StoodIn {
            places: Places::quartered(128 * twice),
            links: 8 * twice,
            readers: 64,
            ..OWN
        }
        .project()
    });
}

#[test]
fn twice_the_places_each_standing_in_for_what_twice_the_nodes_read_open_in_proportion() {
    grows_in_proportion(|n| {
        let twice = n.isqrt();
        StoodIn {
            places: Places::quartered(128 * twice),
            links: 1,
            readers: 256 * twice,
            ..OWN
        }
        .project()
    });
}

#[test]
fn chains_four_times_as_long_to_what_four_times_the_nodes_read_open_in_proportion() {
    grows_in_proportion(|n| {
        StoodIn {
            links: 8 * n,
            readers: 256 * n,
            ..OWN
        }
        .project()
    });
}

#[test]
fn chains_four_times_as_long_to_a_curve_a_modulation_reads_open_in_proportion() {
    // What every place stands in for is read by the curve of a modulation, so each place
    // is followed for a modulation that comes round there.
    grows_in_proportion(|n| {
        StoodIn {
            links: 8 * n,
            readers: 256 * n,
            moved: Moved::Through,
            ..OWN
        }
        .project()
    });
}

#[test]
fn four_times_the_instances_of_sections_that_stand_in_for_what_four_times_the_nodes_read_open_in_proportion(
) {
    // Instances hold nothing of their own and read as their sections do.
    grows_in_proportion(|n| {
        StoodIn {
            places: Places {
                sections: 16,
                instances: 128 * n,
            },
            readers: 256 * n,
            instances_too: false,
            ..OWN
        }
        .project()
    });
}
