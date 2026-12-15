//! What checking a song's sections and instances spends, as the song grows: a song
//! four times as large, in every way it grows at once, spends at most twelve times as
//! many readings, four times over with one more than the logarithm of four; a song that
//! would spend more than the limit is refused having spent no more than it; and a
//! stand-in that names a node the song does not hold is refused before anything is
//! worked out from any.

use super::shapes::*;
use super::*;
use crate::material::node::notes_looked_at;

/// How many times as many readings checking a song four times as large may spend:
/// `4 × (1 + log₂ 4)`.
const FOUR_TIMES: usize = 12;

/// The readings checking a song spends, which is whole.
fn readings(shape: Shape) -> Readings {
    let (project, tally) = shape.counted();
    assert_eq!(project.err(), None);
    tally.readings
}

/// The readings spent on a song and on one four times as large, the second at most
/// [`FOUR_TIMES`] the first, each in all and of nodes resolved again.
fn grown(small: Shape, large: Shape) -> [(usize, usize); 2] {
    let (small, large) = (readings(small), readings(large));
    assert!(
        large.spent() <= FOUR_TIMES * small.spent(),
        "{large:?} against {small:?}"
    );
    let nodes = |readings: Readings| readings.of(Reading::Node);
    [(small.spent(), large.spent()), (nodes(small), nodes(large))]
}

#[test]
fn a_stand_in_of_its_own_in_each_place_that_nothing_reads_costs_its_stand_ins_alone() {
    // A section looks at its stand-in, marks the node it stands in for, asks twice to
    // follow it, and looks through what it reads in place of the node twice, once to tell
    // it from what each place before it reads and once to change it: six. An instance
    // does so with its own stand-in and, following and looking through, its section's
    // too: ten.
    let each = |instances| stand_in_each(Places::quartered(instances));
    let [spent, nodes] = grown(each(64), each(256));
    assert_eq!(spent, (16 * 6 + 64 * 10, 64 * 6 + 256 * 10));
    assert_eq!(nodes, (0, 0));
}

#[test]
fn chains_stood_in_count_each_link_above_once_where_places_read_alike() {
    // Half of the chains are stood in for by the other half, two in each place, in turn:
    // four ways and then sixteen, and the thirty transpositions above each root read
    // otherwise for each.
    let chains = |instances, chains| deep_chains_stood_in(Places::quartered(instances), chains, 2);
    let [spent, nodes] = grown(chains(32, 8), chains(128, 32));
    assert_eq!(spent, (848, 4 * 848));
    assert_eq!(nodes, (240, 960));
}

#[test]
fn many_stood_in_for_count_each_stack_above_once_for_each_way_they_are_read() {
    let many = |each| many_stood_in(Places::quartered(16), each);
    let [spent, nodes] = grown(many(64), many(256));
    assert_eq!(spent, (8_704, 33_856));
    assert_eq!(nodes, (192, 4 * 192));
}

#[test]
fn one_stood_in_everywhere_counts_its_readers_once_for_each_way_it_is_read() {
    // Sixteen ways, whatever the places, and each reversal above read otherwise in each.
    let everywhere =
        |nodes, instances| one_stood_in_everywhere(nodes, Places::quartered(instances));
    let [spent, nodes] = grown(everywhere(256, 16), everywhere(1024, 64));
    assert_eq!(spent, (4_199, 17_615));
    assert_eq!(nodes, (16 * (256 - 17), 16 * (1024 - 17)));
}

#[test]
fn stand_ins_of_the_same_shape_cost_their_readers_nothing_however_they_combine() {
    // What they cost is marking, once, every node built from what any place stands in
    // for, which here is every join; and their stand-ins.
    let alike = |instances, readers, alternatives| {
        alike(Places::quartered(instances), readers, alternatives)
    };
    let [spent, nodes] = grown(alike(64, 256, 4), alike(256, 1024, 8));
    assert_eq!(spent, (9_357, 37_465));
    assert_eq!(nodes, (0, 0));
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
    let grown = |moved| grown(chained(32, 64, moved), chained(128, 256, moved));
    let moved = [Moved::Nothing, Moved::Apart, Moved::Through];
    assert_eq!(
        moved.map(grown),
        [
            [(1_112, 4_466), (258, 1_050)],
            [(1_224, 4_914), (258, 1_050)],
            [(1_517, 6_101), (66, 282)],
        ]
    );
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
        tally.readings.of(Reading::Followed)
    };
    let moved = [Moved::Nothing, Moved::Apart, Moved::Through];
    assert_eq!(moved.map(followed), [0, 0, 66]);
}

#[test]
fn following_round_a_modulation_goes_no_further_than_what_may_read_otherwise() {
    // The section is followed from what stands in, which an instance stands a curve in
    // for, so it may read otherwise; nothing it reads can, however deep, and is not
    // followed.
    for below in [0, 20] {
        let (project, tally) = stood_on_apart(below).counted();
        assert_eq!(project.err(), None);
        assert_eq!(tally.readings.of(Reading::Followed), 1);
    }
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
    let [spent, nodes] = grown(one(32, 64), one(128, 256));
    assert_eq!(spent, (961, 3_841));
    assert_eq!(nodes, (64, 256));
}

#[test]
fn places_that_read_alike_are_checked_once() {
    // The reversal standing in is walked down to the rhythm it reverses, which the last
    // place stands in for, and the stacks above what it stands in for are resolved again:
    // once, however many places stand it in. The last place, an instance, stands in what
    // its section does as well, and walks the reversal once more over its own rhythm.
    let alike = |instances| alike_over_what_is_stood_in(Places::quartered(instances), 64);
    let [spent, nodes] = grown(alike(16), alike(64));
    assert_eq!(spent, (322, 682));
    assert_eq!(nodes, (2 + 64 + 1, 2 + 64 + 1));
}

#[test]
fn a_song_as_one_is_written_counts_what_its_variations_change() {
    let [spent, nodes] = grown(written(4), written(16));
    assert_eq!(spent, (237, 805));
    assert_eq!(nodes, (48, 72));
}

#[test]
fn a_root_many_read_stood_in_by_every_place_counts_each_reader_in_each() {
    // Every place reads the root at a length of its own, so each of the five hundred
    // transpositions above it reads otherwise in each of sixty-four places.
    let places = Places {
        sections: 16,
        instances: 48,
    };
    let spent = readings(shared_root(places, 500));
    assert_eq!(spent.of(Reading::Node), 64 * 500);
    assert_eq!(spent.spent(), 32_948);
}

#[test]
fn a_song_spending_more_than_the_limit_is_refused_having_spent_no_more_than_it() {
    // A song may spend 262,144 readings. Its 1,280 places each reading 195 joins
    // otherwise spend 261,680, of them 249,600 on the joins; at 196 each they would spend
    // 262,976, and the check stops having spent the limit.
    assert_eq!(arrangement::Limit::Readings.most(), 262_144);
    let places = Places::quartered(1024);
    assert_eq!(places.count(), 1280);
    let spent = readings(every_place_otherwise(places, 195));
    assert_eq!(
        (spent.spent(), spent.of(Reading::Node)),
        (261_680, 1280 * 195)
    );
    let (project, tally) = every_place_otherwise(places, 196).counted();
    assert!(
        matches!(project, Err(Refused::Readings { .. })),
        "{project:?}"
    );
    assert_eq!(tally.readings.spent(), 262_144);
}

#[test]
fn a_stand_in_naming_a_node_not_there_is_refused_before_anything_is_worked_out() {
    // A section standing forty thousand nodes the song does not hold in for as many
    // others is refused at the first, having looked at that one.
    let absent_node = Refused::NoNode(NodeId::new(1_000_000).unwrap());
    let (project, tally) = absent(40_000, 1024).counted();
    assert_eq!(project.err(), Some(absent_node.clone()));
    assert_eq!(tally.readings.spent(), 1);
    // The last of 256 instances names one, under a section standing a thousand in: each
    // place's own stand-ins are looked at once and what they stand in for marked, and
    // nothing is followed or resolved.
    let (project, tally) = wide_then_absent(1000, 256).counted();
    assert_eq!(project.err(), Some(absent_node));
    let spent = |reading| tally.readings.of(reading);
    let kinds = [
        Reading::StandIn,
        Reading::Marked,
        Reading::Node,
        Reading::Followed,
    ];
    assert_eq!(kinds.map(spent), [1000 + 256, 1000 + 255, 0, 0]);
}

#[test]
fn instances_that_each_follow_their_sections_stand_ins_again_spend_no_more_than_the_limit() {
    // Each instance stands one of its own in over its section's: it follows the
    // section's stand-ins again, and is refused once that is more than may be spent.
    let most = arrangement::Limit::Readings.most();
    let refused = |instance| {
        Err(Refused::Readings {
            at: SettingsRef::Instance(InstanceId::new(instance).unwrap()),
        })
    };
    let shapes = [
        (wide(250, 64), Ok(49_507)),
        (wide(1000, 256), refused(86)),
        (wide(4000, 1024), refused(21)),
        (wide_kept(250, 64), Ok(66_151)),
        (wide_kept(750, 256), refused(86)),
        (wide_kept(1500, 512), refused(42)),
        (wide_kept(3000, 1024), refused(21)),
    ];
    for (shape, expected) in shapes {
        let (project, tally) = shape.counted();
        let spent = tally.readings.spent();
        assert!(spent <= most, "{spent}");
        assert_eq!(project.map(|_| spent), expected);
    }
}

/// What making a song's nodes and checking the song each look at of notes, to say how
/// their nodes come round, and what checking it spends in all and of nodes resolved
/// again.
fn looked_at(shape: impl FnOnce() -> Shape) -> [usize; 4] {
    let (shape, made) = notes_looked_at(shape);
    let ((project, tally), checked) = notes_looked_at(|| shape.counted());
    assert_eq!(project.err(), None);
    let readings = tally.readings;
    [made, checked, readings.spent(), readings.of(Reading::Node)]
}

#[test]
fn a_phrase_read_below_a_stand_in_in_every_place_looks_at_its_notes_once() {
    // The phrase says how it comes round as its notes are written, and walking it below
    // what it stands in for looks at none of them, however many places and notes there
    // are. Of eighty places the first stands another phrase in for it, as do the four
    // instances of that section, and it is walked in the other seventy-five; of three
    // hundred and twenty, in three hundred and fifteen.
    let read =
        |instances, steps| looked_at(|| notes_stood_in(Places::quartered(instances), steps, 4));
    assert_eq!(
        [read(64, 16), read(256, 16), read(64, 64), read(256, 64)],
        [
            [16 * 4, 0, 747, 75],
            [16 * 4, 0, 3_003, 315],
            [64 * 4, 0, 747, 75],
            [64 * 4, 0, 3_003, 315],
        ]
    );
}

#[test]
fn variations_read_otherwise_in_every_place_look_at_their_notes_once() {
    // Each of sixteen variations says how it comes round as its changes are written, and
    // reading it again in each place, over what the place stands in for what it varies,
    // looks at none of them: eighty places read each of the sixteen otherwise, and three
    // hundred and twenty, whether the variations vary one phrase or two.
    let read = |instances, bases, steps| {
        looked_at(|| varied_everywhere(Places::quartered(instances), bases, 16, steps, 4))
    };
    assert_eq!(
        [
            read(64, 1, 16),
            read(256, 1, 16),
            read(64, 1, 64),
            read(64, 2, 16),
            read(256, 2, 64),
        ],
        [
            [16 * 16 * 4, 0, 1_856, 80 * 16],
            [16 * 16 * 4, 0, 7_376, 320 * 16],
            [16 * 64 * 4, 0, 1_856, 80 * 16],
            [16 * 16 * 4, 0, 2_336, 80 * 16],
            [16 * 64 * 4, 0, 9_296, 320 * 16],
        ]
    );
}
