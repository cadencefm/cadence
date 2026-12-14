use super::*;

mod addresses;
use crate::arrangement::item::{Item, Play, What};
use crate::arrangement::lane::{Lane, LaneName, Launch};
use crate::arrangement::section::{Instance, Section, SectionName};
use crate::material::node::{Body, Node, ValuePoint};
use crate::material::transform::Transform;
use cadence_id::{id, SectionId};
use cadence_music::event::NoteEvent;
use cadence_notation::name;
use cadence_sound::instrument::Instrument;
use cadence_sound::mixer::{EffectDevice, EffectKindTag, MixerName, ModKindTag, Modulator, Rack};
use cadence_sound::mixer::{StripRef, ValueMode};

const SYNTH: RackId = id!(RackId(1));
const BUS: RackId = id!(RackId(2));
const BASS: LaneId = id!(LaneId(1));
const NOTES: NodeId = id!(NodeId(1));
const RHYTHM: NodeId = id!(NodeId(2));
const DEGREES: NodeId = id!(NodeId(3));
const OTHER_NOTES: NodeId = id!(NodeId(4));
const VERSE: SectionId = id!(SectionId(1));
const FIRST: InstanceId = id!(InstanceId(1));

fn node(id: NodeId, body: Body) -> Node {
    Node::new(id, None, body).unwrap()
}

fn notes(length_steps: u32) -> Body {
    Body::Notes {
        length_steps,
        events: vec![NoteEvent::degree(0, 0)],
    }
}

fn plays(id: u64, start: i32, node: NodeId) -> Item {
    let play = What::Play(Play::of(node));
    Item::new(ItemId::new(id).unwrap(), BASS, start, 16, play).unwrap()
}

/// Sixteen bars of common time: a synth and a bus, one lane playing the synth, four
/// nodes, a 64-step verse at the start, and one item on the song.
fn song() -> Project {
    let mut draft = Project::titled(name!("Afterglow")).draft();
    for made in [
        node(NOTES, notes(16)),
        node(
            RHYTHM,
            Body::Rhythm {
                steps: vec![true, false],
            },
        ),
        node(
            DEGREES,
            Body::Values {
                unit: ValueUnit::Degrees,
                period: 8,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 2.0,
                }],
            },
        ),
        node(OTHER_NOTES, notes(32)),
    ] {
        draft.nodes.put(made);
    }
    let synth = Rack::playing(SYNTH, name!("Synth"), Instrument::default_synth()).unwrap();
    draft.mixer.add_rack(synth).unwrap();
    draft
        .mixer
        .add_rack(Rack::empty(BUS, name!("Bus")))
        .unwrap();
    draft
        .arrangement
        .put_lane(Lane::new(BASS, LaneName::new("Bass").unwrap(), SYNTH));
    draft
        .arrangement
        .put_section(Section::new(VERSE, SectionName::new("Verse").unwrap(), 64));
    draft
        .arrangement
        .put_instance(Instance::new(FIRST, VERSE, 0));
    draft
        .arrangement
        .put_item(SheetRef::Song, plays(1, 64, NOTES))
        .unwrap();
    draft.finish().unwrap()
}

/// What a change to the song is refused for.
fn refused(change: impl FnOnce(&mut Draft)) -> Option<Refused> {
    let mut draft = song().draft();
    change(&mut draft);
    draft.finish().err()
}

fn verse(draft: &Draft) -> Section {
    draft.arrangement.section(VERSE).unwrap().clone()
}

#[test]
fn a_project_is_its_parts_whole_together() {
    let song = song();
    assert_eq!(song.steps(), 256);
    assert!(song.bar_map().is_uniform());
    assert_eq!(song.song().title.as_str(), "Afterglow");
    assert_eq!(song.nodes().len(), 4);
    assert_eq!(song.mixer().racks().len(), 2);
    assert_eq!(song.arrangement().items().count(), 1);
    let empty = Project::titled(name!("Untitled"));
    assert_eq!(
        Project::new(
            empty.song().clone(),
            Nodes::default(),
            Mixer::default(),
            Arrangement::default(),
            Modulations::default(),
            Macros::default(),
        ),
        Ok(empty)
    );
    assert_eq!(refused(|_| {}), None);
}

#[test]
fn a_part_that_is_not_whole_in_itself_keeps_the_draft_from_finishing() {
    assert!(matches!(
        refused(|draft| draft.nodes.put(node(
            NOTES,
            Body::Apply {
                transform: Transform::Reverse,
                bypassed: false,
                main: NOTES,
                sides: Vec::new(),
            }
        ))),
        Some(Refused::Nodes(nodes::Refused::Mistyped(Mistyped::Cycle(
            NOTES
        ))))
    ));
    assert!(matches!(
        refused(|draft| draft
            .arrangement
            .put_item(SheetRef::Song, plays(2, -4, NOTES))
            .unwrap()),
        Some(Refused::Arrangement(arrangement::Refused::OnSong { .. }))
    ));
}

#[test]
fn a_lane_plays_a_rack_that_can_be_played() {
    let on = |rack| {
        refused(|draft| {
            let lane = Lane::new(BASS, LaneName::new("Bass").unwrap(), rack);
            draft.arrangement.put_lane(lane);
        })
    };
    let nowhere = id!(RackId(9));
    assert_eq!(
        on(BUS),
        Some(Refused::Unplayable {
            lane: BASS,
            rack: BUS
        })
    );
    assert_eq!(
        on(nowhere),
        Some(Refused::Unplayable {
            lane: BASS,
            rack: nowhere
        })
    );
    assert_eq!(
        refused(|draft| drop(draft.mixer.remove_rack(SYNTH))),
        Some(Refused::Unplayable {
            lane: BASS,
            rack: SYNTH
        })
    );
}

#[test]
fn what_is_played_yields_notes() {
    let item = ItemId::new(2).unwrap();
    assert_eq!(
        refused(|draft| draft
            .arrangement
            .put_item(SheetRef::Song, plays(2, 96, RHYTHM))
            .unwrap()),
        Some(Refused::NotNotes {
            node: RHYTHM,
            by: Player::Item(item)
        })
    );
    let gone = id!(NodeId(9));
    assert_eq!(
        refused(|draft| draft
            .arrangement
            .put_item(SheetRef::Section(VERSE), plays(2, 0, gone))
            .unwrap()),
        Some(Refused::NoNode(gone))
    );
    let launching = |node| {
        refused(|draft| {
            let mut lane = draft.arrangement.lane(BASS).unwrap().clone();
            lane.launch = vec![Launch::of(node)];
            draft.arrangement.put_lane(lane);
        })
    };
    assert_eq!(launching(OTHER_NOTES), None);
    assert_eq!(
        launching(DEGREES),
        Some(Refused::NotNotes {
            node: DEGREES,
            by: Player::Launch(BASS)
        })
    );
}

#[test]
fn a_harmony_is_a_degree_curve() {
    assert_eq!(refused(|draft| draft.song.harmony = Some(DEGREES)), None);
    assert_eq!(
        refused(|draft| draft.song.harmony = Some(NOTES)),
        Some(Refused::Harmony {
            at: SheetRef::Song,
            node: NOTES
        })
    );
    let in_verse = |node| {
        refused(|draft| {
            let mut verse = verse(draft);
            verse.conductor.harmony = Some(node);
            draft.arrangement.put_section(verse);
        })
    };
    assert_eq!(in_verse(DEGREES), None);
    assert_eq!(
        in_verse(RHYTHM),
        Some(Refused::Harmony {
            at: SheetRef::Section(VERSE),
            node: RHYTHM
        })
    );
}

#[test]
fn everything_fits_inside_the_song() {
    let ends = |start| {
        refused(|draft| {
            draft
                .arrangement
                .put_item(SheetRef::Song, plays(2, start, NOTES))
                .unwrap()
        })
    };
    assert_eq!(ends(240), None);
    assert_eq!(
        ends(241),
        Some(Refused::PastEnd(Part::Item(ItemId::new(2).unwrap())))
    );
    let second = id!(InstanceId(2));
    let placed = |start| {
        refused(|draft| {
            draft
                .arrangement
                .put_instance(Instance::new(second, VERSE, start))
        })
    };
    assert_eq!(placed(192), None);
    assert_eq!(placed(193), Some(Refused::PastEnd(Part::Instance(second))));
    assert_eq!(
        refused(|draft| draft.song.bars = BarCount::new(2).unwrap()),
        Some(Refused::PastEnd(Part::Section(VERSE)))
    );
}

#[test]
fn a_section_in_another_meter_changes_where_the_song_ends() {
    let mut draft = song().draft();
    let mut verse = verse(&draft);
    verse.conductor.time_signature = Some(TimeSignature::new(7, 8).unwrap());
    verse.length = 56;
    draft.arrangement.put_section(verse);
    let song = draft.finish().unwrap();
    assert!(!song.bar_map().is_uniform());
    assert_eq!(song.bar_map().bar_start(4), 56);
    assert_eq!(song.steps(), 56 + 12 * 16);
}

#[test]
fn a_stand_in_is_of_the_kind_it_stands_in_for_and_leaves_a_graph() {
    let standing = |node, stand_in| {
        refused(|draft| {
            let mut verse = verse(draft);
            verse.stand_ins.set(node, Some(stand_in));
            draft.arrangement.put_section(verse);
        })
    };
    let at = SheetRef::Section(VERSE);
    assert_eq!(standing(NOTES, OTHER_NOTES), None);
    assert_eq!(
        standing(NOTES, RHYTHM),
        Some(Refused::StandIn {
            at,
            node: NOTES,
            stand_in: RHYTHM
        })
    );
    let gone = id!(NodeId(9));
    assert_eq!(standing(NOTES, gone), Some(Refused::NoNode(gone)));

    let round = refused(|draft| {
        let reversed = Body::Apply {
            transform: Transform::Reverse,
            bypassed: false,
            main: NOTES,
            sides: Vec::new(),
        };
        draft.nodes.put(node(OTHER_NOTES, reversed));
        let mut first = draft.arrangement.instance(FIRST).unwrap().clone();
        first.stand_ins.set(NOTES, Some(OTHER_NOTES));
        draft.arrangement.put_instance(first);
    });
    assert_eq!(
        round,
        Some(Refused::StoodIn {
            at: SheetRef::Instance(FIRST),
            why: Mistyped::Cycle(NOTES)
        })
    );
}

#[test]
fn the_mixer_follows_lanes_and_nodes_that_are_there() {
    let wobble = id!(ModulatorId(1));
    let triggered = |lane| {
        refused(|draft| {
            let modulator =
                Modulator::of(wobble, MixerName::new("Wobble").unwrap(), ModKindTag::Lfo);
            draft
                .mixer
                .add_modulator(StripRef::Master, modulator)
                .unwrap();
            draft
                .mixer
                .set_modulator_trigger(StripRef::Master, wobble, Some(lane))
                .unwrap();
        })
    };
    let nowhere = id!(LaneId(9));
    assert_eq!(triggered(BASS), None);
    assert_eq!(triggered(nowhere), Some(Refused::NoLane(nowhere)));

    let sweep = id!(EffectId(1));
    let following = |node| {
        refused(|draft| {
            let name = MixerName::new("Sweep").unwrap();
            let device = EffectDevice::of(sweep, name, EffectKindTag::Filter);
            let EffectKind::Filter(mut filter) = *device.kind() else {
                unreachable!("a filter was asked for");
            };
            filter.env_node_id = Some(node);
            draft
                .mixer
                .add_effect(StripRef::Rack(BUS), device, None)
                .unwrap();
            draft
                .mixer
                .replace_effect_settings(sweep, EffectKind::Filter(filter))
                .unwrap();
        })
    };
    assert_eq!(following(RHYTHM), None);
    assert_eq!(
        following(DEGREES),
        Some(Refused::FilterFollows {
            effect: sweep,
            node: DEGREES
        })
    );
    let gone = id!(NodeId(9));
    assert_eq!(following(gone), Some(Refused::NoNode(gone)));
}

#[test]
fn a_lane_or_a_node_taken_away_takes_what_followed_it() {
    let wobble = id!(ModulatorId(1));
    let mut draft = song().draft();
    let modulator = Modulator::of(wobble, MixerName::new("Wobble").unwrap(), ModKindTag::Lfo);
    draft
        .mixer
        .add_modulator(StripRef::Master, modulator)
        .unwrap();
    draft
        .mixer
        .set_modulator_trigger(StripRef::Master, wobble, Some(BASS))
        .unwrap();
    let mut verse = verse(&draft);
    verse.stand_ins.set(OTHER_NOTES, Some(NOTES));
    draft.arrangement.put_section(verse);
    let song = draft.finish().unwrap();

    let mut draft = song.draft();
    assert_eq!(draft.remove_lane(BASS).map(|lane| lane.id), Ok(BASS));
    let without_lane = draft.finish().unwrap();
    assert_eq!(
        without_lane.mixer().master().modulators()[0].trigger_lane(),
        None
    );
    assert_eq!(without_lane.arrangement().items().count(), 0);

    let mut draft = song.draft();
    assert_eq!(
        draft.remove_node(OTHER_NOTES).map(|node| node.id()),
        Ok(OTHER_NOTES)
    );
    let without_node = draft.finish().unwrap();
    assert!(without_node
        .arrangement()
        .section(VERSE)
        .unwrap()
        .stand_ins
        .is_empty());

    let mut draft = song.draft();
    draft.remove_node(NOTES).unwrap();
    assert_eq!(draft.finish().err(), Some(Refused::NoNode(NOTES)));
}

#[test]
fn a_songs_own_settings_are_checked_with_the_rest() {
    assert_eq!(refused(|draft| draft.song.feel = Some(0.2)), None);
    assert!(matches!(
        refused(|draft| draft.song.feel = Some(0.9)),
        Some(Refused::Feel(_))
    ));
    let waiting = |launch| refused(|draft| draft.song.timing.launch = launch);
    assert_eq!(waiting(Boundary::Bars { count: 4 }), None);
    assert_eq!(waiting(Boundary::Bars { count: 0 }), Some(Refused::Timing));
    assert_eq!(waiting(Boundary::Bars { count: 65 }), Some(Refused::Timing));
    assert_eq!(waiting(Boundary::Cycle { node: NOTES }), None);
    let gone = id!(NodeId(9));
    assert_eq!(
        waiting(Boundary::Cycle { node: gone }),
        Some(Refused::NoNode(gone))
    );
    assert_eq!(
        refused(|draft| draft.song.timing.late_tolerance_steps = 5),
        Some(Refused::Timing)
    );
}
