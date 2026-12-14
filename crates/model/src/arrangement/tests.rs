use super::context::{ConductorParam, VoiceParam};
use super::item::{Play, What};
use super::lane::{LaneName, Launch};
use super::section::{InstanceEdit, SectionName, Setting};
use super::*;
use cadence_id::{id, RackId};
use cadence_music::event::{NoteEvent, StepChange};
use cadence_music::key::Key;
use cadence_music::time::TimeSignature;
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

fn add(at: SheetRef, item: Item) -> Edit {
    Edit::AddItem { at, item }
}

/// The arrangement these edits leave, when each is made and it is still one.
fn edited(
    song: &Arrangement,
    edits: impl IntoIterator<Item = Edit>,
) -> Result<Arrangement, Refused> {
    let mut draft = song.draft();
    for edit in edits {
        draft.apply(edit)?;
    }
    draft.finish()
}

/// Two lanes, a 64-step verse placed at steps 0 and 64, and one item on each sheet.
fn song() -> Arrangement {
    let edits = [
        Edit::AddLane(lane(BASS, "Bass")),
        Edit::AddLane(lane(LEAD, "Lead")),
        Edit::AddSection(section(VERSE, "Verse", 64)),
        Edit::AddInstance(Instance::new(FIRST, VERSE, 0)),
        Edit::AddInstance(Instance::new(SECOND, VERSE, 64)),
        add(SheetRef::Song, plays(1, BASS, 0)),
        add(SheetRef::Section(VERSE), plays(2, LEAD, -4)),
        add(SheetRef::Instance(SECOND), silence(3, LEAD, 16)),
    ];
    edited(&Arrangement::default(), edits).unwrap()
}

/// What edits to the song are refused for, by an edit or when the draft finishes.
fn refused(edits: impl IntoIterator<Item = Edit>) -> Option<Refused> {
    edited(&song(), edits).err()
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
    assert_eq!(draft.apply(Edit::RemoveLane(BASS)), Ok(()));
    assert_eq!(song.lanes().len(), 2);
    assert_eq!(draft.finish().unwrap().lanes().len(), 1);

    let mut draft = song.draft();
    let namesake = Edit::AddLane(lane(id!(LaneId(3)), "Bass"));
    assert_eq!(draft.apply(namesake), Ok(()));
    assert_eq!(draft.lanes().len(), 3);
    assert_eq!(draft.finish(), Err(Refused::NameTaken("Bass".into())));
}

#[test]
fn every_part_that_is_named_is_there() {
    let nowhere = id!(LaneId(9));
    assert_eq!(
        refused([add(SheetRef::Song, plays(4, nowhere, 32))]),
        Some(Refused::Absent(Part::Lane(nowhere)))
    );
    let gone = id!(InstanceId(9));
    let reading = Play {
        context: ContextMode::Instance(gone),
        ..Play::of(NOTES)
    };
    assert_eq!(
        refused([add(SheetRef::Song, playing(4, BASS, 32, reading))]),
        Some(Refused::Absent(Part::Instance(gone)))
    );
    let chorus = id!(SectionId(2));
    assert_eq!(
        refused([Edit::AddInstance(Instance::new(gone, chorus, 128))]),
        Some(Refused::Absent(Part::Section(chorus)))
    );
    assert_eq!(
        refused([Edit::Instance {
            instance: SECOND,
            edit: InstanceEdit::Section(chorus)
        }]),
        Some(Refused::Absent(Part::Section(chorus)))
    );

    // An edit that names a part that is not there is refused, and changes nothing.
    let absent = [
        (
            add(SheetRef::Section(chorus), plays(4, BASS, 0)),
            Part::Section(chorus),
        ),
        (
            add(SheetRef::Instance(gone), plays(4, BASS, 0)),
            Part::Instance(gone),
        ),
        (Edit::RemoveItem(item_id(9)), Part::Item(item_id(9))),
        (
            Edit::Item {
                item: item_id(9),
                edit: item::Edit::What(What::Silence),
            },
            Part::Item(item_id(9)),
        ),
        (Edit::RemoveLane(nowhere), Part::Lane(nowhere)),
        (
            Edit::MoveLane {
                lane: nowhere,
                to: 0,
            },
            Part::Lane(nowhere),
        ),
        (
            Edit::Lane {
                lane: nowhere,
                edit: lane::Edit::Rack(RACK),
            },
            Part::Lane(nowhere),
        ),
        (Edit::RemoveSection(chorus), Part::Section(chorus)),
        (
            Edit::Section {
                section: chorus,
                edit: section::Edit::Length(8),
            },
            Part::Section(chorus),
        ),
        (Edit::RemoveInstance(gone), Part::Instance(gone)),
        (
            Edit::Instance {
                instance: gone,
                edit: InstanceEdit::Start(0),
            },
            Part::Instance(gone),
        ),
    ];
    let mut draft = song().draft();
    for (edit, part) in absent {
        assert_eq!(draft.apply(edit), Err(Refused::Absent(part)));
    }
    assert_eq!(draft, song().draft());
}

#[test]
fn an_identity_and_a_name_are_held_once() {
    let twice = [
        (
            add(SheetRef::Instance(FIRST), plays(1, LEAD, 32)),
            Part::Item(item_id(1)),
        ),
        (Edit::AddLane(lane(BASS, "Sub")), Part::Lane(BASS)),
        (
            Edit::AddSection(section(VERSE, "Chorus", 16)),
            Part::Section(VERSE),
        ),
        (
            Edit::AddInstance(Instance::new(FIRST, VERSE, 128)),
            Part::Instance(FIRST),
        ),
    ];
    let mut draft = song().draft();
    for (edit, part) in twice {
        assert_eq!(draft.apply(edit), Err(Refused::Twice(part)));
    }
    assert_eq!(draft, song().draft());
    assert_eq!(
        refused([Edit::AddSection(section(id!(SectionId(2)), "Verse", 16))]),
        Some(Refused::NameTaken("Verse".into()))
    );
    assert_eq!(
        refused([Edit::Lane {
            lane: LEAD,
            edit: lane::Edit::Rename(LaneName::new("Bass").unwrap())
        }]),
        Some(Refused::NameTaken("Bass".into()))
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
        draft.apply(add(SheetRef::Song, plays(4, BASS, 8))),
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
            refused([add(SheetRef::Song, item)]),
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
        refused([
            add(SheetRef::Section(VERSE), playing(4, BASS, -8, by_section)),
            add(SheetRef::Instance(FIRST), silence(5, BASS, 32)),
        ]),
        None
    );
}

#[test]
fn instances_lie_on_the_song_without_overlapping() {
    let third = id!(InstanceId(3));
    let placed = |start| refused([Edit::AddInstance(Instance::new(third, VERSE, start))]);
    assert_eq!(
        placed(100),
        Some(Refused::InstancesOverlap {
            instance: third,
            with: SECOND
        })
    );
    assert_eq!(placed(128), None);
    let most = MAX_SONG_STEPS as u32;
    assert_eq!(placed(most - 63), Some(Refused::PastEnd(third)));

    let moved = |start| {
        refused([Edit::Instance {
            instance: SECOND,
            edit: InstanceEdit::Start(start),
        }])
    };
    assert_eq!(moved(200), None);
    assert_eq!(
        moved(32),
        Some(Refused::InstancesOverlap {
            instance: SECOND,
            with: FIRST
        })
    );
    let long = |length| {
        refused([Edit::Section {
            section: VERSE,
            edit: section::Edit::Length(length),
        }])
    };
    assert_eq!(long(0), Some(Refused::SectionLength(VERSE)));
    assert_eq!(long(32), None);
    assert_eq!(
        long(65),
        Some(Refused::InstancesOverlap {
            instance: SECOND,
            with: FIRST
        })
    );
}

#[test]
fn what_is_taken_away_takes_what_was_written_for_it() {
    let without_lead = edited(&song(), [Edit::RemoveLane(LEAD)]).unwrap();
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
    let readers = [
        add(SheetRef::Song, playing(4, BASS, 32, reading(SECOND))),
        add(
            SheetRef::Section(VERSE),
            playing(5, BASS, 0, reading(FIRST)),
        ),
    ];
    let with_readers = edited(&song(), readers).unwrap();

    let one_left = edited(&with_readers, [Edit::RemoveInstance(SECOND)]).unwrap();
    let context =
        |song: &Arrangement, id| song.item(item_id(id)).unwrap().1.play().unwrap().context;
    assert_eq!(context(&one_left, 4), ContextMode::Follow);
    assert_eq!(context(&one_left, 5), ContextMode::Instance(FIRST));
    assert!(one_left.item(item_id(3)).is_none());

    let none_left = edited(&with_readers, [Edit::RemoveSection(VERSE)]).unwrap();
    assert!(none_left.instances().is_empty() && none_left.sections().is_empty());
    assert_eq!(context(&none_left, 4), ContextMode::Follow);
    assert_eq!(none_left.items().count(), 2);
}

#[test]
fn a_lane_has_its_place_and_one_launch_slot_for_a_node() {
    let mut draft = song().draft();
    assert_eq!(draft.apply(Edit::MoveLane { lane: LEAD, to: 0 }), Ok(()));
    assert_eq!(
        draft.apply(Edit::MoveLane { lane: LEAD, to: 2 }),
        Err(Refused::NoPosition(2))
    );
    assert_eq!(
        draft.lanes().iter().map(|lane| lane.id).collect::<Vec<_>>(),
        [LEAD, BASS]
    );

    // A launch slot is added after the others, or changed where it stands.
    let on_bass = |edit| Edit::Lane { lane: BASS, edit };
    let other = id!(NodeId(2));
    let restarted = Launch {
        phase: Phase::Restart,
        offset: 4,
        ..Launch::of(NOTES)
    };
    let slots = [
        on_bass(lane::Edit::Launch(Launch::of(NOTES))),
        on_bass(lane::Edit::Launch(Launch::of(other))),
        on_bass(lane::Edit::Launch(restarted)),
        on_bass(lane::Edit::Rack(id!(RackId(2)))),
    ];
    let launching = edited(&song(), slots).unwrap();
    let bass = launching.lane(BASS).unwrap();
    assert_eq!(bass.launch, [restarted, Launch::of(other)]);
    assert_eq!(bass.rack, id!(RackId(2)));
    let dropped = edited(&launching, [on_bass(lane::Edit::Unlaunch(NOTES))]).unwrap();
    assert_eq!(dropped.lane(BASS).unwrap().launch, [Launch::of(other)]);
    let mut draft = dropped.draft();
    assert_eq!(
        draft.apply(on_bass(lane::Edit::Unlaunch(NOTES))),
        Err(Refused::NotLaunched {
            lane: BASS,
            node: NOTES
        })
    );
    assert_eq!(draft, dropped.draft());

    // A lane made by hand is held to the same rules when the draft finishes.
    let made = |launch: Vec<Launch>| {
        let mut sub = lane(id!(LaneId(3)), "Sub");
        sub.launch = launch;
        refused([Edit::AddLane(sub)])
    };
    assert_eq!(made(vec![Launch::of(NOTES), Launch::of(other)]), None);
    assert_eq!(
        made(vec![Launch::of(NOTES), Launch::of(NOTES)]),
        Some(Refused::LaunchTwice {
            lane: id!(LaneId(3)),
            node: NOTES
        })
    );
    let far = Launch {
        offset: -(MAX_OFFSET as i32) - 1,
        ..Launch::of(NOTES)
    };
    assert_eq!(
        refused([on_bass(lane::Edit::Launch(far))]),
        Some(Refused::LaunchOffset {
            lane: BASS,
            node: NOTES
        })
    );
    let many = (1..=33).map(|number| {
        let node = NodeId::new(number).unwrap();
        on_bass(lane::Edit::Launch(Launch::of(node)))
    });
    assert_eq!(refused(many), Some(Refused::Full(Limit::LaneLaunches)));
}

#[test]
fn an_item_is_placed_played_and_excepted_where_it_is_written() {
    let on = |item, edit| Edit::Item {
        item: item_id(item),
        edit,
    };
    let place = |lane, start, length| item::Edit::Place {
        lane,
        start,
        length,
    };
    let except = |step, events| item::Edit::Except { step, events };
    let fill = || Some(vec![NoteEvent::degree(0, 4)]);

    // An exception is written at its step, and goes when the item ends before it.
    let excepted = [
        on(1, except(12, fill())),
        on(1, except(2, Some(Vec::new()))),
    ];
    let song = edited(&song(), excepted).unwrap();
    let exceptions = |song: &Arrangement| {
        let (_, item) = song.item(item_id(1)).unwrap();
        item.play().unwrap().exceptions.clone()
    };
    let written = StepChange::events(12, vec![NoteEvent::degree(12, 4)]);
    assert_eq!(exceptions(&song), [StepChange::rest(2), written]);
    let shorter = edited(&song, [on(1, place(BASS, 8, 8))]).unwrap();
    let (at, item) = shorter.item(item_id(1)).unwrap();
    assert_eq!((at, item.start(), item.end()), (SheetRef::Song, 8, 16));
    assert_eq!(exceptions(&shorter), [StepChange::rest(2)]);
    let left = edited(&shorter, [on(1, except(2, None))]).unwrap();
    assert_eq!(exceptions(&left), []);

    // An item stays on its sheet, and lies over nothing else there.
    let moved = edited(&song, [on(2, place(BASS, 60, 16))]).unwrap();
    let (at, item) = moved.item(item_id(2)).unwrap();
    assert_eq!((at, item.lane()), (SheetRef::Section(VERSE), BASS));
    let beside = add(SheetRef::Song, plays(4, BASS, 16));
    let mut draft = edited(&song, [beside]).unwrap().draft();
    let before = draft.clone();
    assert_eq!(
        draft.apply(on(4, place(BASS, 8, 16))),
        Err(Refused::Clash(Clash::Overlap {
            item: item_id(4),
            with: item_id(1)
        }))
    );
    let refusals = [
        (on(4, place(BASS, 16, 0)), Misplaced::Length),
        (on(4, except(16, fill())), Misplaced::Exception { step: 16 }),
        (on(3, except(0, fill())), Misplaced::Silence),
    ];
    for (edit, why) in refusals {
        let Edit::Item { item, .. } = edit else {
            unreachable!()
        };
        assert_eq!(draft.apply(edit), Err(Refused::Item { item, why }));
    }
    assert_eq!(draft, before);

    // What it does is replaced whole: a silence plays, and its sheet is asked whether
    // it may hold that.
    let other = id!(NodeId(2));
    let playing_other = What::Play(Play::in_section(other));
    let now = edited(&song, [on(3, item::Edit::What(playing_other.clone()))]).unwrap();
    assert_eq!(now.item(item_id(3)).unwrap().1.what(), &playing_other);
    assert_eq!(
        refused([on(1, item::Edit::What(What::Silence))]),
        Some(Refused::OnSong {
            item: item_id(1),
            why: OnSong::Silence
        })
    );
}

#[test]
fn a_section_and_an_instance_set_what_sounds_in_them() {
    let other = id!(NodeId(2));
    let key = Key::new(62, vec![0, 2, 3, 5, 7, 8, 10]).unwrap();
    let waltz = TimeSignature::new(3, 4).unwrap();
    let in_verse = |setting| Edit::Section {
        section: VERSE,
        edit: section::Edit::Setting(setting),
    };
    let in_second = |setting| Edit::Instance {
        instance: SECOND,
        edit: InstanceEdit::Setting(setting),
    };
    let stand_in = |stand_in| Setting::StandIn {
        node: NOTES,
        stand_in,
    };
    let set = [
        Edit::Section {
            section: VERSE,
            edit: section::Edit::Rename(SectionName::new("Refrain").unwrap()),
        },
        in_verse(Setting::Key(Some(key.clone()))),
        in_verse(Setting::Harmony(Some(other))),
        in_verse(stand_in(Some(other))),
        in_second(Setting::TimeSignature(Some(waltz))),
        in_second(stand_in(Some(other))),
        in_second(stand_in(None)),
        Edit::Set {
            param: ContextParam::Instance {
                instance: SECOND,
                param: ConductorParam::Tempo,
            },
            value: Some(90.0),
        },
    ];
    let song = edited(&song(), set).unwrap();
    let (verse, second) = (song.section(VERSE).unwrap(), song.instance(SECOND).unwrap());
    assert_eq!(verse.name.as_str(), "Refrain");
    assert_eq!(
        (verse.conductor.key.as_ref(), verse.conductor.harmony),
        (Some(&key), Some(other))
    );
    assert_eq!(verse.stand_ins.get(NOTES), Some(other));
    assert_eq!(second.conductor.time_signature, Some(waltz));
    assert_eq!(second.conductor.get(ConductorParam::Tempo), Some(90.0));
    assert!(second.stand_ins.is_empty());

    let cleared = edited(&song, [in_verse(Setting::Key(None))]).unwrap();
    assert_eq!(cleared.section(VERSE).unwrap().conductor.key, None);

    // A parameter is set where it is, or the edit says why not.
    let lane_feel = ContextParam::Lane {
        lane: BASS,
        param: VoiceParam::Feel,
    };
    let silent = ContextParam::Item {
        item: item_id(3),
        param: VoiceParam::Transpose,
    };
    let mut draft = song.draft();
    let before = draft.clone();
    for (param, value) in [(lane_feel, Some(7.0)), (silent, Some(1.0))] {
        let refused = draft.apply(Edit::Set { param, value });
        assert!(matches!(refused, Err(Refused::Param { param: at, .. }) if at == param));
    }
    assert_eq!(draft, before);
    assert_eq!(
        draft.apply(Edit::Set {
            param: lane_feel,
            value: Some(0.25)
        }),
        Ok(())
    );
    assert_eq!(draft.written(lane_feel), Some(0.25));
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
fn what_the_arrangement_reads_can_be_read_from_another_node() {
    let (other, third) = (id!(NodeId(2)), id!(NodeId(3)));
    let stand_in = |node, stand_in| Setting::StandIn {
        node,
        stand_in: Some(stand_in),
    };
    let in_verse = |setting| Edit::Section {
        section: VERSE,
        edit: section::Edit::Setting(setting),
    };
    let in_second = |setting| Edit::Instance {
        instance: SECOND,
        edit: InstanceEdit::Setting(setting),
    };
    let reading = [
        Edit::Lane {
            lane: BASS,
            edit: lane::Edit::Launch(Launch::of(NOTES)),
        },
        in_verse(Setting::Harmony(Some(NOTES))),
        in_verse(stand_in(other, NOTES)),
        in_second(Setting::Harmony(Some(other))),
        in_second(stand_in(NOTES, other)),
        in_second(stand_in(third, NOTES)),
    ];
    let song = edited(&song(), reading).unwrap();
    let reads = |held: &Contents| {
        let mut reads: Vec<_> = held.reads().collect();
        reads.sort();
        reads
    };
    // Two items, a launch slot, a harmony and two stand-ins read the notes; a harmony
    // and a stand-in read the other node. The notes stood in for are not a reading.
    assert_eq!(
        reads(&song),
        [NOTES, NOTES, NOTES, NOTES, NOTES, NOTES, other, other]
    );

    let mut draft = song.draft();
    draft.read_instead(NOTES, third);
    assert_eq!(
        reads(&draft),
        [other, other, third, third, third, third, third]
    );
    // The node stood in for stays the one stood in for, and a node is not left
    // standing in for itself.
    let second = draft.instance(SECOND).unwrap();
    assert_eq!(
        second.stand_ins.iter().collect::<Vec<_>>(),
        [(NOTES, other)]
    );
    let verse = draft.section(VERSE).unwrap();
    assert_eq!(verse.stand_ins.get(other), Some(third));
    assert_eq!(verse.conductor.harmony, Some(third));
    assert_eq!(draft.lane(BASS).unwrap().launch, [Launch::of(third)]);
}

#[test]
fn a_node_taken_away_is_stood_in_for_nowhere() {
    let other = id!(NodeId(2));
    let stand_in = |node, stand_in| Setting::StandIn {
        node,
        stand_in: Some(stand_in),
    };
    let in_second = |setting| Edit::Instance {
        instance: SECOND,
        edit: InstanceEdit::Setting(setting),
    };
    let mut draft = song().draft();
    let stood_in = [
        Edit::Section {
            section: VERSE,
            edit: section::Edit::Setting(stand_in(NOTES, other)),
        },
        in_second(stand_in(NOTES, other)),
        in_second(stand_in(other, NOTES)),
    ];
    for edit in stood_in {
        assert_eq!(draft.apply(edit), Ok(()));
    }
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
