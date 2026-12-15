//! What checking a song reads otherwise than the song, as the song grows: a song four
//! times as large, in every way it grows at once, counts at most twelve times as many
//! readings, four times over with one more than the logarithm of four; and a song that
//! reads more otherwise than the limit is refused having counted the limit and no more.

use super::shapes::*;
use super::*;

/// How many times as many readings checking a song four times as large may count:
/// `4 × (1 + log₂ 4)`.
const FOUR_TIMES: usize = 12;

/// The readings checking a song counts, which is whole.
fn readings(shape: Shape) -> usize {
    let (project, tally) = shape.counted();
    assert_eq!(project.err(), None);
    tally.readings.counted()
}

/// The readings counted for a song and for one four times as large, the second at most
/// [`FOUR_TIMES`] the first.
fn grown(small: Shape, large: Shape) -> (usize, usize) {
    let (small, large) = (readings(small), readings(large));
    assert!(large <= FOUR_TIMES * small, "{large} against {small}");
    (small, large)
}

#[test]
fn a_stand_in_of_its_own_in_each_place_that_nothing_reads_counts_nothing() {
    let each = |instances| stand_in_each(Places::quartered(instances));
    assert_eq!(grown(each(64), each(256)), (0, 0));
}

#[test]
fn chains_stood_in_count_each_link_above_once_where_places_read_alike() {
    // Half of the chains are stood in for by the other half, two in each place, in turn:
    // four ways and then sixteen, and the thirty transpositions above each root read
    // otherwise for each.
    let chains = |instances, chains| deep_chains_stood_in(Places::quartered(instances), chains, 2);
    assert_eq!(grown(chains(32, 8), chains(128, 32)), (240, 960));
}

#[test]
fn many_stood_in_for_count_each_stack_above_once_for_each_way_they_are_read() {
    let many = |instances, each| many_stood_in(Places::quartered(instances), each);
    let (small, large) = grown(many(16, 64), many(64, 256));
    assert!(small > 0, "a stack reads what is stood in for otherwise");
    assert_eq!(large, 4 * small);
}

#[test]
fn one_stood_in_everywhere_counts_its_readers_once_for_each_way_it_is_read() {
    // Sixteen ways, whatever the places, and each reversal above read otherwise in each.
    let everywhere =
        |nodes, instances| one_stood_in_everywhere(nodes, Places::quartered(instances));
    let (small, large) = grown(everywhere(256, 16), everywhere(1024, 64));
    assert_eq!((small, large), (16 * (256 - 17), 16 * (1024 - 17)));
}

#[test]
fn stand_ins_of_the_same_shape_cost_their_readers_nothing_however_they_combine() {
    let alike = |instances, readers, alternatives| {
        alike(Places::quartered(instances), readers, alternatives)
    };
    assert_eq!(grown(alike(64, 256, 4), alike(256, 1024, 8)), (0, 0));
}

#[test]
fn a_chain_of_its_own_in_each_place_counts_what_reads_it_once_for_each_way_it_is_read() {
    // Each place's chain ends where the next place's passes, so what each stands in is
    // itself stood in for elsewhere: below it and, where a modulation's curve reads
    // what is stood in for, round from it, it is read as that place reads it.
    let chained = |instances, readers, moved| {
        StoodIn {
            places: Places::quartered(instances),
            links: 2,
            readers,
            inputs: 4,
            own: true,
            instances_too: true,
            moved,
        }
        .shape()
    };
    for moved in [Moved::Nothing, Moved::Apart, Moved::Through] {
        let (small, _) = grown(chained(32, 64, moved), chained(128, 256, moved));
        assert!(small > 0, "{moved:?}");
    }
}

#[test]
fn what_each_place_follows_round_a_modulation_is_counted() {
    // Only where a modulation's curve reads what a place stands in for is the place
    // followed round from what stands in, and each step of it is a reading.
    let followed = |moved| {
        let shape = StoodIn {
            places: Places::quartered(32),
            links: 2,
            readers: 64,
            inputs: 4,
            own: true,
            instances_too: true,
            moved,
        };
        let (project, tally) = shape.shape().counted();
        assert_eq!(project.err(), None);
        tally.readings.followed()
    };
    let moved = [Moved::Nothing, Moved::Apart, Moved::Through];
    assert_eq!(moved.map(followed), [0, 0, 66]);
}

#[test]
fn places_holding_one_chain_count_its_readers_once() {
    let one = |instances, readers| {
        StoodIn {
            places: Places::quartered(instances),
            links: 3,
            readers,
            inputs: 4,
            own: false,
            instances_too: true,
            moved: Moved::Nothing,
        }
        .shape()
    };
    assert_eq!(grown(one(32, 64), one(128, 256)), (64, 256));
}

#[test]
fn places_that_read_alike_are_checked_once() {
    // The reversal standing in is walked down to the rhythm it reverses, which the last
    // place stands in for, and the stacks above what it stands in for are resolved again:
    // once, however many places stand it in. The last place, an instance, stands in what
    // its section does as well, and walks the reversal once more over its own rhythm.
    let alike = |instances| alike_over_what_is_stood_in(Places::quartered(instances), 64);
    assert_eq!(grown(alike(16), alike(64)), (2 + 64 + 1, 2 + 64 + 1));
}

#[test]
fn a_song_as_one_is_written_counts_what_its_variations_change() {
    let (small, large) = grown(written(4), written(16));
    assert!(small > 0);
    assert!(large <= 4 * small);
}

#[test]
fn a_root_many_read_stood_in_by_every_place_counts_each_reader_in_each() {
    // Every place reads the root at a length of its own, so each of the five hundred
    // transpositions above it reads otherwise in each of sixty-four places.
    let places = Places {
        sections: 16,
        instances: 48,
    };
    assert_eq!(readings(shared_root(places, 500)), 64 * 500);
}

#[test]
fn a_song_reading_more_otherwise_than_the_limit_is_refused_having_counted_the_limit() {
    // A song may change 262,144 readings. Its 1,280 places each reading 204 nodes
    // otherwise change 261,120; at 205 each they would change 262,400, and the count
    // stops at the limit.
    assert_eq!(arrangement::Limit::Readings.most(), 262_144);
    let places = Places::quartered(1024);
    assert_eq!(places.count(), 1280);
    assert_eq!(readings(every_place_otherwise(places, 204)), 261_120);
    let (project, tally) = every_place_otherwise(places, 205).counted();
    assert!(
        matches!(project, Err(Refused::Readings { .. })),
        "{project:?}"
    );
    assert_eq!(tally.readings.counted(), 262_144);
}
