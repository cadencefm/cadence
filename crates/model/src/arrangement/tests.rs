use super::item::{Play, What};
use super::lane::{LaneName, Launch};
use super::section::SectionName;
use super::*;
use cadence_id::{id, RackId};
use cadence_notation::name::Name;

const RACK: RackId = id!(RackId(1));
const BASS: LaneId = id!(LaneId(1));
const LEAD: LaneId = id!(LaneId(2));
const NOTES: NodeId = id!(NodeId(1));
const VERSE: SectionId = id!(SectionId(1));
const FIRST: InstanceId = id!(InstanceId(1));
const SECOND: InstanceId = id!(InstanceId(2));

fn item_id(number: u64) -> ItemId {
    ItemId::new(number).unwrap()
}

fn lane(id: LaneId, name: &str) -> Lane {
    Lane::new(id, LaneName::new(name).unwrap(), RACK)
}

fn section(id: SectionId, name: &str, length: u32) -> Section {
    Section::new(id, SectionName::new(name).unwrap(), length)
}

fn playing(id: u64, lane: LaneId, start: i32, play: Play) -> Item {
    Item::new(item_id(id), lane, start, 16, What::Play(play)).unwrap()
}

fn plays(id: u64, lane: LaneId, start: i32) -> Item {
    playing(id, lane, start, Play::of(NOTES))
}

fn silence(id: u64, lane: LaneId, start: i32) -> Item {
    Item::new(item_id(id), lane, start, 16, What::Silence).unwrap()
}

/// Two lanes, a 64-step verse placed at steps 0 and 64, and one item on each sheet.
fn song() -> Arrangement {
    let mut draft = Arrangement::default().draft();
    draft.put_lane(lane(BASS, "Bass"));
    draft.put_lane(lane(LEAD, "Lead"));
    draft.put_section(section(VERSE, "Verse", 64));
    draft.put_instance(Instance::new(FIRST, VERSE, 0));
    draft.put_instance(Instance::new(SECOND, VERSE, 64));
    draft.put_item(SheetRef::Song, plays(1, BASS, 0)).unwrap();
    draft
        .put_item(SheetRef::Section(VERSE), plays(2, LEAD, -4))
        .unwrap();
    draft
        .put_item(SheetRef::Instance(SECOND), silence(3, LEAD, 16))
        .unwrap();
    draft.finish().unwrap()
}

/// What a change to the song is refused for.
fn refused(change: impl FnOnce(&mut Draft)) -> Option<Refused> {
    let mut draft = song().draft();
    change(&mut draft);
    draft.finish().err()
}

#[test]
fn an_arrangement_holds_lanes_and_three_kinds_of_sheet() {
    let song = song();
    assert_eq!(
        song.lanes().iter().map(|lane| lane.id).collect::<Vec<_>>(),
        [BASS, LEAD]
    );
    assert_eq!(song.sheets().count(), 4);
    assert_eq!(song.items().count(), 3);
    assert_eq!(
        song.item(item_id(2)).map(|(at, _)| at),
        Some(SheetRef::Section(VERSE))
    );
    assert_eq!(
        song.item(item_id(3)).map(|(at, _)| at),
        Some(SheetRef::Instance(SECOND))
    );
    assert_eq!(song.span(song.instance(SECOND).unwrap()), Some((64, 128)));
    assert_eq!(song.next_lane_id(), LaneId::new(3));
    assert_eq!(song.next_item_id(), Some(item_id(4)));
    assert_eq!(song.next_section_id(), SectionId::new(2));
    assert_eq!(song.next_instance_id(), InstanceId::new(3));
    assert_eq!(Arrangement::default().items().count(), 0);
}

#[test]
fn a_draft_changes_nothing_until_it_is_finished_whole() {
    let song = song();
    let mut draft = song.draft();
    draft.remove_lane(BASS).unwrap();
    assert_eq!(song.lanes().len(), 2);
    assert_eq!(draft.finish().unwrap().lanes().len(), 1);

    let mut draft = song.draft();
    draft.put_lane(lane(id!(LaneId(3)), "Bass"));
    assert_eq!(draft.lanes().len(), 3);
    assert_eq!(draft.finish(), Err(Refused::NameTaken("Bass".into())));
}

#[test]
fn every_part_that_is_named_is_there() {
    let nowhere = id!(LaneId(9));
    assert_eq!(
        refused(|draft| draft
            .put_item(SheetRef::Song, plays(4, nowhere, 32))
            .unwrap()),
        Some(Refused::Absent(Part::Lane(nowhere)))
    );
    let gone = id!(InstanceId(9));
    let reading = Play {
        context: ContextMode::Instance(gone),
        ..Play::of(NOTES)
    };
    assert_eq!(
        refused(|draft| draft
            .put_item(SheetRef::Song, playing(4, BASS, 32, reading))
            .unwrap()),
        Some(Refused::Absent(Part::Instance(gone)))
    );
    let chorus = id!(SectionId(2));
    assert_eq!(
        refused(|draft| draft.put_instance(Instance::new(gone, chorus, 128))),
        Some(Refused::Absent(Part::Section(chorus)))
    );
    let mut draft = song().draft();
    assert_eq!(
        draft.put_item(SheetRef::Section(chorus), plays(4, BASS, 0)),
        Err(Refused::Absent(Part::Section(chorus)))
    );
    assert_eq!(
        draft.remove_item(item_id(9)),
        Err(Refused::Absent(Part::Item(item_id(9))))
    );
    assert_eq!(
        draft.remove_lane(nowhere).err(),
        Some(Refused::Absent(Part::Lane(nowhere)))
    );
}

#[test]
fn an_identity_and_a_name_are_held_once() {
    assert_eq!(
        refused(|draft| draft
            .put_item(SheetRef::Instance(FIRST), plays(1, LEAD, 32))
            .unwrap()),
        Some(Refused::Twice(Part::Item(item_id(1))))
    );
    assert_eq!(
        refused(|draft| draft.put_section(section(id!(SectionId(2)), "Verse", 16))),
        Some(Refused::NameTaken("Verse".into()))
    );
    let twice = Arrangement::new(
        vec![lane(BASS, "Bass"), lane(BASS, "Lead")],
        Sheet::default(),
        Vec::new(),
        Vec::new(),
    );
    assert_eq!(twice, Err(Refused::Twice(Part::Lane(BASS))));
    let mut draft = song().draft();
    assert_eq!(
        draft.put_item(SheetRef::Song, plays(4, BASS, 8)),
        Err(Refused::Clash(Clash::Overlap {
            item: item_id(4),
            with: item_id(1)
        }))
    );
}

#[test]
fn the_songs_own_sheet_holds_only_what_says_something_there() {
    let on_song = |item: Item, why| {
        let id = item.id();
        assert_eq!(
            refused(|draft| draft.put_item(SheetRef::Song, item).unwrap()),
            Some(Refused::OnSong { item: id, why })
        );
    };
    on_song(silence(4, BASS, 32), OnSong::Silence);
    on_song(plays(4, BASS, -20), OnSong::BeforeStart);
    let by_section = Play {
        phase: Phase::Section,
        ..Play::of(NOTES)
    };
    on_song(
        playing(4, BASS, 32, by_section.clone()),
        OnSong::SectionClock,
    );
    assert_eq!(
        refused(|draft| {
            draft
                .put_item(SheetRef::Section(VERSE), playing(4, BASS, -8, by_section))
                .unwrap();
            draft
                .put_item(SheetRef::Instance(FIRST), silence(5, BASS, 32))
                .unwrap();
        }),
        None
    );
}

#[test]
fn instances_lie_on_the_song_without_overlapping() {
    let third = id!(InstanceId(3));
    assert_eq!(
        refused(|draft| draft.put_instance(Instance::new(third, VERSE, 100))),
        Some(Refused::InstancesOverlap {
            instance: third,
            with: SECOND
        })
    );
    assert_eq!(
        refused(|draft| draft.put_instance(Instance::new(third, VERSE, 128))),
        None
    );
    assert_eq!(
        refused(|draft| draft.put_instance(Instance::new(SECOND, VERSE, 200))),
        None
    );
    let most = MAX_SONG_STEPS as u32;
    assert_eq!(
        refused(|draft| draft.put_instance(Instance::new(third, VERSE, most - 63))),
        Some(Refused::PastEnd(third))
    );
    assert_eq!(
        refused(|draft| draft.put_section(section(VERSE, "Verse", 0))),
        Some(Refused::SectionLength(VERSE))
    );
    assert_eq!(
        refused(|draft| draft.put_section(section(VERSE, "Verse", 65))),
        Some(Refused::InstancesOverlap {
            instance: SECOND,
            with: FIRST
        })
    );
}

#[test]
fn what_is_taken_away_takes_what_was_written_for_it() {
    let mut draft = song().draft();
    assert_eq!(draft.remove_lane(LEAD).map(|lane| lane.id), Ok(LEAD));
    let without_lead = draft.finish().unwrap();
    assert_eq!(
        without_lead
            .items()
            .map(|(_, item)| item.id())
            .collect::<Vec<_>>(),
        [item_id(1)]
    );

    let reading = |instance| Play {
        context: ContextMode::Instance(instance),
        ..Play::of(NOTES)
    };
    let mut draft = song().draft();
    draft
        .put_item(SheetRef::Song, playing(4, BASS, 32, reading(SECOND)))
        .unwrap();
    draft
        .put_item(
            SheetRef::Section(VERSE),
            playing(5, BASS, 0, reading(FIRST)),
        )
        .unwrap();
    let with_readers = draft.finish().unwrap();

    let mut draft = with_readers.draft();
    assert_eq!(
        draft.remove_instance(SECOND).map(|instance| instance.id),
        Ok(SECOND)
    );
    let one_left = draft.finish().unwrap();
    let context =
        |song: &Arrangement, id| song.item(item_id(id)).unwrap().1.play().unwrap().context;
    assert_eq!(context(&one_left, 4), ContextMode::Follow);
    assert_eq!(context(&one_left, 5), ContextMode::Instance(FIRST));
    assert!(one_left.item(item_id(3)).is_none());

    let mut draft = with_readers.draft();
    assert_eq!(
        draft.remove_section(VERSE).map(|section| section.id),
        Ok(VERSE)
    );
    let none_left = draft.finish().unwrap();
    assert!(none_left.instances().is_empty() && none_left.sections().is_empty());
    assert_eq!(context(&none_left, 4), ContextMode::Follow);
    assert_eq!(none_left.items().count(), 2);
}

#[test]
fn a_lane_has_its_place_and_one_launch_slot_for_a_node() {
    let mut draft = song().draft();
    assert_eq!(draft.reorder_lane(LEAD, 0), Ok(()));
    assert_eq!(draft.reorder_lane(LEAD, 2), Err(Refused::NoPosition(2)));
    assert_eq!(
        draft.lanes().iter().map(|lane| lane.id).collect::<Vec<_>>(),
        [LEAD, BASS]
    );

    let launching = |launch: Vec<Launch>| {
        refused(|draft| {
            let mut bass = lane(BASS, "Bass");
            bass.launch = launch;
            draft.put_lane(bass);
        })
    };
    let other = id!(NodeId(2));
    assert_eq!(launching(vec![Launch::of(NOTES), Launch::of(other)]), None);
    assert_eq!(
        launching(vec![Launch::of(NOTES), Launch::of(NOTES)]),
        Some(Refused::LaunchTwice {
            lane: BASS,
            node: NOTES
        })
    );
    let far = Launch {
        offset: -(MAX_OFFSET as i32) - 1,
        ..Launch::of(NOTES)
    };
    assert_eq!(
        launching(vec![far]),
        Some(Refused::LaunchOffset {
            lane: BASS,
            node: NOTES
        })
    );
    let many = (1..=33)
        .map(|number| Launch::of(NodeId::new(number).unwrap()))
        .collect();
    assert_eq!(launching(many), Some(Refused::Full(Limit::LaneLaunches)));
}

#[test]
fn an_arrangement_holds_only_so_much() {
    let lanes = (1..=33)
        .map(|number| lane(LaneId::new(number).unwrap(), &format!("Lane {number}")))
        .collect();
    let full = Arrangement::new(lanes, Sheet::default(), Vec::new(), Vec::new());
    assert_eq!(full, Err(Refused::Full(Limit::Lanes)));
    assert_eq!(Limit::Items.most(), 4096);
    let _: Name<120> = LaneName::new("Bass").unwrap();
}

#[test]
fn a_node_taken_away_is_stood_in_for_nowhere() {
    let other = id!(NodeId(2));
    let mut draft = song().draft();
    let mut verse = draft.section(VERSE).unwrap().clone();
    verse.stand_ins.set(NOTES, Some(other));
    draft.put_section(verse);
    let mut second = draft.instance(SECOND).unwrap().clone();
    second.stand_ins.set(NOTES, Some(other));
    second.stand_ins.set(other, Some(NOTES));
    draft.put_instance(second);
    draft.forget_node(NOTES);
    let song = draft.finish().unwrap();
    assert!(song.section(VERSE).unwrap().stand_ins.is_empty());
    assert_eq!(
        song.instance(SECOND)
            .unwrap()
            .stand_ins
            .iter()
            .collect::<Vec<_>>(),
        [(other, NOTES)]
    );
}
