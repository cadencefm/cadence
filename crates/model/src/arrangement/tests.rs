use super::context::{ConductorParam, VoiceParam};
use super::item::{Phase, Play, What};
use super::laid::Shown;
use super::lane::{LaneName, Launch};
use super::section::{InstanceEdit, SectionName};
use super::*;
use crate::address::Address;
use cadence_id::{id, RackId};
use cadence_music::key::Key;
use cadence_music::note::{Note, Written};
use cadence_music::scale::Scale;
use cadence_music::time::TimeSignature;
use cadence_notation::name::Name;
use cadence_notation::note::MidiNote;

const RACK: RackId = id!(RackId(1));
const BASS: LaneId = id!(LaneId(1));
const LEAD: LaneId = id!(LaneId(2));
const NOTES: NodeId = id!(NodeId(1));
const VERSE: SectionId = id!(SectionId(1));
const FIRST: InstanceId = id!(InstanceId(1));
const SECOND: InstanceId = id!(InstanceId(2));

const IN_VERSE: SettingsRef = SettingsRef::Section(VERSE);
const IN_SECOND: SettingsRef = SettingsRef::Instance(SECOND);

fn in_verse(setting: Setting) -> Edit {
    let at = IN_VERSE;
    Edit::Setting { at, setting }
}

fn in_second(setting: Setting) -> Edit {
    let at = IN_SECOND;
    Edit::Setting { at, setting }
}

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
    let second = song.placed(SECOND).unwrap();
    assert_eq!((second.start(), second.end()), (64, 128));
    assert_eq!(song.next_lane_id(), LaneId::new(3));
    assert_eq!(song.next_item_id(), Some(item_id(4)));
    assert_eq!(song.next_section_id(), SectionId::new(2));
    assert_eq!(song.next_instance_id(), InstanceId::new(3));
    assert_eq!(Arrangement::default().items().count(), 0);
}

#[test]
fn a_draft_changes_nothing_until_it_is_finished_whole() {
    let song = song();
    // A draft holds what the arrangement it is drafted from holds, item for item.
    let held: &Contents = &song;
    assert_eq!(held, &*song.draft());
    assert_eq!(*song.draft().finish().unwrap(), *held);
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
fn arrangements_that_place_their_sections_otherwise_are_not_alike() {
    let placed = |starts: &[u32]| {
        let instances = starts.iter().enumerate().map(|(index, start)| {
            Instance::new(InstanceId::new(1 + index as u64).unwrap(), VERSE, *start)
        });
        let sections = vec![section(VERSE, "Verse", 16)];
        Arrangement::new(Vec::new(), Sheet::default(), sections, instances.collect()).unwrap()
    };
    assert_eq!(placed(&[0, 16]), placed(&[0, 16]));
    assert_ne!(placed(&[0, 16]), placed(&[0, 32]));
    assert_ne!(placed(&[0, 16]), placed(&[0]));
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
    // The longest song is 131,072 steps.
    assert_eq!(placed(131_072 - 63), Some(Refused::PastEnd(third)));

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
        offset: -1_048_577,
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
    let except = |step, notes| item::Edit::Except { step, notes };
    let fill = [Note::degree(4)];

    // An exception is written at its step, and goes when the item ends before it.
    let excepted = [
        on(1, except(12, Some(fill.to_vec()))),
        on(1, except(2, Some(Vec::new()))),
    ];
    let song = edited(&song(), excepted).unwrap();
    let exceptions = |song: &Arrangement| {
        let (_, item) = song.item(item_id(1)).unwrap();
        item.play().unwrap().exceptions.clone()
    };
    let written = |steps: &[(u32, &[Note])]| steps.iter().copied().collect::<Written>();
    assert_eq!(exceptions(&song), written(&[(2, &[]), (12, &fill)]));
    let shorter = edited(&song, [on(1, place(BASS, 8, 8))]).unwrap();
    let (at, item) = shorter.item(item_id(1)).unwrap();
    assert_eq!((at, item.start(), item.end()), (SheetRef::Song, 8, 16));
    assert_eq!(exceptions(&shorter), written(&[(2, &[])]));
    let left = edited(&shorter, [on(1, except(2, None))]).unwrap();
    assert_eq!(exceptions(&left), Written::new());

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
        (
            on(4, except(16, Some(fill.to_vec()))),
            Misplaced::Exception { step: 16 },
        ),
        (on(3, except(0, Some(fill.to_vec()))), Misplaced::Silence),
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
    let key = Key::new(MidiNote::nearest(62), Scale::MINOR);
    let waltz = TimeSignature::new(3, 4).unwrap();
    let stand_in = |stand_in| Setting::StandIn {
        node: NOTES,
        stand_in,
    };
    let set = [
        Edit::Section {
            section: VERSE,
            edit: section::Edit::Rename(SectionName::new("Refrain").unwrap()),
        },
        in_verse(Setting::Key(Some(key))),
        in_verse(Setting::Harmony(Some(other))),
        in_verse(stand_in(Some(other))),
        in_second(Setting::TimeSignature(Some(waltz))),
        in_second(stand_in(Some(other))),
        in_second(stand_in(None)),
        Edit::Set {
            param: ContextParam::Conductor {
                at: IN_SECOND,
                param: ConductorParam::Tempo,
            },
            value: Some(90.0),
        },
    ];
    let song = edited(&song(), set).unwrap();
    let (verse, second) = (song.section(VERSE).unwrap(), song.instance(SECOND).unwrap());
    assert_eq!(verse.name.as_str(), "Refrain");
    assert_eq!(
        (
            verse.settings.conductor.key.as_ref(),
            verse.settings.conductor.harmony
        ),
        (Some(&key), Some(other))
    );
    assert_eq!(verse.settings.stand_ins.get(NOTES), Some(other));
    assert_eq!(second.settings.conductor.time_signature, Some(waltz));
    assert_eq!(
        second.settings.conductor.get(ConductorParam::Tempo),
        Some(90.0)
    );
    assert!(second.settings.stand_ins.is_empty());

    let cleared = edited(&song, [in_verse(Setting::Key(None))]).unwrap();
    assert_eq!(cleared.section(VERSE).unwrap().settings.conductor.key, None);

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

    // A section or an instance that is not there sets nothing, and has no settings to
    // ask after.
    let (no_section, no_instance) = (id!(SectionId(9)), id!(InstanceId(9)));
    let nowhere = [
        (SettingsRef::Section(no_section), Part::Section(no_section)),
        (
            SettingsRef::Instance(no_instance),
            Part::Instance(no_instance),
        ),
    ];
    for (at, part) in nowhere {
        let setting = Setting::Harmony(Some(other));
        let refused = draft.apply(Edit::Setting { at, setting });
        assert_eq!(refused, Err(Refused::Absent(part)));
        assert!(draft.settings_of(at).is_none());
        let param = ConductorParam::Tempo;
        assert!(draft.spec(ContextParam::Conductor { at, param }).is_none());
    }
    // Every section's settings are told of, then every instance's.
    let whose: Vec<_> = draft.settings().map(|(at, _)| at).collect();
    let first = SettingsRef::Instance(FIRST);
    assert_eq!(whose, [IN_VERSE, first, IN_SECOND]);
    assert_eq!(SheetRef::from(IN_SECOND), SheetRef::Instance(SECOND));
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
    let second = IN_SECOND;
    let by_second = song.readers().filter(|(reader, _)| {
        matches!(reader, Reader::Harmony(at) | Reader::StandIn { at, .. } if *at == second)
    });
    let by_second: Vec<_> = by_second.collect();
    let stands = |of| Reader::StandIn { at: second, of };
    assert_eq!(
        by_second,
        [
            (Reader::Harmony(second), other),
            (stands(NOTES), other),
            (stands(third), NOTES)
        ]
    );
    let launched = (Reader::Launch(BASS), NOTES);
    assert!(song.readers().any(|read| read == launched));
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
        second.settings.stand_ins.iter().collect::<Vec<_>>(),
        [(NOTES, other)]
    );
    let verse = draft.section(VERSE).unwrap();
    assert_eq!(verse.settings.stand_ins.get(other), Some(third));
    assert_eq!(verse.settings.conductor.harmony, Some(third));
    assert_eq!(draft.lane(BASS).unwrap().launch, [Launch::of(third)]);
}

#[test]
fn a_node_taken_away_is_stood_in_for_nowhere() {
    let other = id!(NodeId(2));
    let stand_in = |node, stand_in| Setting::StandIn {
        node,
        stand_in: Some(stand_in),
    };
    let mut draft = song().draft();
    let stood_in = [
        in_verse(stand_in(NOTES, other)),
        in_second(stand_in(NOTES, other)),
        in_second(stand_in(other, NOTES)),
    ];
    for edit in stood_in {
        assert_eq!(draft.apply(edit), Ok(()));
    }
    draft.forget_nodes(&HashSet::from([NOTES]));
    let song = draft.finish().unwrap();
    assert!(song.section(VERSE).unwrap().settings.stand_ins.is_empty());
    assert_eq!(
        song.instance(SECOND)
            .unwrap()
            .settings
            .stand_ins
            .iter()
            .collect::<Vec<_>>(),
        [(other, NOTES)]
    );
}

const CHORUS: SectionId = id!(SectionId(2));
const THIRD: InstanceId = id!(InstanceId(3));

fn long(id: u64, start: i32, length: u32, what: What) -> Item {
    Item::new(item_id(id), LEAD, start, length, what).unwrap()
}

fn sounding(id: u64, start: i32, length: u32) -> Item {
    long(id, start, length, What::Play(Play::in_section(NOTES)))
}

fn quiet(id: u64, start: i32, length: u32) -> Item {
    long(id, start, length, What::Silence)
}

/// One lane, a 128-step verse from the start and a 64-step chorus after it.
fn two_sections(items: impl IntoIterator<Item = (SheetRef, Item)>) -> Arrangement {
    let form = [
        Edit::AddLane(lane(LEAD, "Lead")),
        Edit::AddSection(section(VERSE, "Verse", 128)),
        Edit::AddSection(section(CHORUS, "Chorus", 64)),
        Edit::AddInstance(Instance::new(FIRST, VERSE, 0)),
        Edit::AddInstance(Instance::new(SECOND, CHORUS, 128)),
    ];
    let items = items.into_iter().map(|(at, item)| add(at, item));
    edited(&Arrangement::default(), form.into_iter().chain(items)).unwrap()
}

/// What shows on the lead lane of a 192-step song: where, which item, written on
/// which sheet, seen in which instance.
fn showing(song: &Arrangement) -> Vec<(u32, u32, u64, SheetRef, Option<InstanceId>)> {
    let lay = song.lay(192);
    let stretch = |shown: &Shown| {
        let laid = shown.laid;
        let within = laid.within().map(|placed| placed.instance.id);
        let item = laid.item().id().get();
        (shown.from, shown.until, item, laid.sheet(), within)
    };
    lay.lane(LEAD).iter().map(stretch).collect()
}

#[test]
fn the_form_is_the_instances_in_the_order_they_play() {
    let song = edited(
        &song(),
        [
            Edit::AddSection(section(CHORUS, "Chorus", 32)),
            Edit::AddInstance(Instance::new(THIRD, CHORUS, 128)),
        ],
    )
    .unwrap();
    let order = |song: &Arrangement| {
        let form = song.form();
        form.iter()
            .map(|placed| placed.instance.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(order(&song), [FIRST, SECOND, THIRD]);
    let swapped = [
        Edit::Instance {
            instance: THIRD,
            edit: InstanceEdit::Start(200),
        },
        Edit::Instance {
            instance: FIRST,
            edit: InstanceEdit::Start(128),
        },
    ];
    let song = edited(&song, swapped).unwrap();
    assert_eq!(order(&song), [SECOND, FIRST, THIRD]);
    let of_verse = song.instances_of(VERSE);
    assert_eq!(
        of_verse
            .iter()
            .map(|instance| instance.id)
            .collect::<Vec<_>>(),
        [SECOND, FIRST]
    );
    assert!(song.instances_of(id!(SectionId(9))).is_empty());

    let at = |step| song.placed_at(step).map(|placed| placed.instance.id);
    assert_eq!(at(0), None);
    assert_eq!(at(64), Some(SECOND));
    assert_eq!(at(127), Some(SECOND));
    assert_eq!(at(128), Some(FIRST));
    assert_eq!(at(192), None);
    assert_eq!(at(231), Some(THIRD));
    assert_eq!(at(232), None);
    assert!(song.placed(id!(InstanceId(9))).is_none());
}

#[test]
fn a_song_step_is_in_the_instance_that_holds_it_and_in_none_outside_them() {
    let in_song = |song: &Arrangement, step| song.placed_at(step).map(|placed| placed.instance.id);
    assert_eq!(in_song(&Arrangement::default(), 0), None);
    assert_eq!(in_song(&Arrangement::default(), 4096), None);

    // A 32-step verse at step 64, and after it a 16-step chorus at step 128 made first.
    let song = Arrangement::new(
        Vec::new(),
        Sheet::default(),
        vec![section(VERSE, "Verse", 32), section(CHORUS, "Chorus", 16)],
        vec![
            Instance::new(FIRST, CHORUS, 128),
            Instance::new(SECOND, VERSE, 64),
        ],
    )
    .unwrap();
    let at = |step| in_song(&song, step);
    assert_eq!(at(0), None, "before the first");
    assert_eq!(at(63), None);
    assert_eq!(at(64), Some(SECOND), "on its first step");
    assert_eq!(at(95), Some(SECOND), "on its last step");
    assert_eq!(at(96), None, "one past its last, between the two");
    assert_eq!(at(127), None);
    assert_eq!(at(128), Some(FIRST));
    assert_eq!(at(143), Some(FIRST));
    assert_eq!(at(144), None, "past the last");
    assert_eq!(at(u64::MAX), None);
}

/// A song of so many 16-step instances of one section placed end to end, each made with
/// an identity that comes before those of the instances it follows.
fn end_to_end(count: u64) -> Arrangement {
    let instances = (0..count).map(|at| {
        let id = InstanceId::new(count - at).unwrap();
        Instance::new(id, VERSE, 16 * at as u32)
    });
    let sections = vec![section(VERSE, "Verse", 16)];
    Arrangement::new(Vec::new(), Sheet::default(), sections, instances.collect()).unwrap()
}

#[test]
fn the_instance_a_step_is_in_is_found_looking_at_one_more_for_each_doubling_of_them() {
    // The most instances looked at for any step of the song, each found as it should be.
    let looked = |count: u64| {
        let song = end_to_end(count);
        let mut most = 0;
        for step in 0..16 * count {
            let mut looked = 0;
            let found = song.last_started(step, &mut looked);
            assert_eq!(
                found.map(|instance| instance.id),
                InstanceId::new(count - step / 16)
            );
            most = most.max(looked);
        }
        most
    };
    let (n, four_n) = (looked(256), looked(1024));
    // Halving 256 instances to one takes 8 looks and halving 1024 takes 10; one more
    // says which side of the one the step is, and one more is the instance found.
    assert_eq!((n, four_n), (10, 12));
    assert!(four_n <= n + 2, "one more for each of the two doublings");
}

#[test]
fn instances_that_start_together_in_a_draft_are_in_the_form_in_the_order_of_their_identities() {
    // A draft may hold instances over each other until it is finished.
    let start = |instance, at| Edit::Instance {
        instance,
        edit: InstanceEdit::Start(at),
    };
    let mut draft = song().draft();
    draft.apply(start(FIRST, 64)).unwrap();
    let form = draft.form().into_iter();
    let form: Vec<_> = form
        .map(|placed| (placed.start(), placed.instance.id))
        .collect();
    assert_eq!(form, [(64, FIRST), (64, SECOND)]);
    draft.apply(start(FIRST, 0)).unwrap();
    draft.apply(start(SECOND, 0)).unwrap();
    let form = draft.form().into_iter();
    let form: Vec<_> = form
        .map(|placed| (placed.start(), placed.instance.id))
        .collect();
    assert_eq!(form, [(0, FIRST), (0, SECOND)]);
}

#[test]
fn what_is_found_by_its_place_its_sheet_or_its_start_is_kept_through_every_change() {
    let sub = id!(LaneId(3));
    let fourth = id!(InstanceId(4));
    let start = |instance, at| Edit::Instance {
        instance,
        edit: InstanceEdit::Start(at),
    };
    let edits = [
        Edit::AddLane(lane(sub, "Sub")),
        Edit::MoveLane { lane: sub, to: 0 },
        Edit::RemoveLane(BASS),
        Edit::AddSection(section(CHORUS, "Chorus", 32)),
        Edit::AddInstance(Instance::new(THIRD, CHORUS, 256)),
        Edit::AddInstance(Instance::new(fourth, CHORUS, 160)),
        start(FIRST, 192),
        Edit::Instance {
            instance: SECOND,
            edit: InstanceEdit::Section(CHORUS),
        },
        Edit::RemoveInstance(fourth),
        Edit::RemoveItem(item_id(3)),
        add(SheetRef::Instance(SECOND), silence(3, LEAD, 0)),
        start(THIRD, 128),
        Edit::RemoveSection(VERSE),
    ];
    let mut draft = song().draft();
    for edit in edits {
        draft.apply(edit).unwrap();
        // What the draft holds is what the same parts made whole hold, and each lane,
        // each item and the form are found where those parts put them.
        let made = Arrangement::new(
            draft.lanes().to_vec(),
            draft.song().clone(),
            draft.sections().to_vec(),
            draft.instances().to_vec(),
        );
        assert_eq!(*made.unwrap(), *draft);
        for held in draft.lanes() {
            assert_eq!(draft.lane(held.id), Some(held));
        }
        for (at, held) in draft.items() {
            assert_eq!(draft.item(held.id()), Some((at, held)));
        }
        let starts = draft.instances().iter().map(|held| (held.start, held.id));
        let mut starts: Vec<_> = starts.collect();
        starts.sort_unstable();
        let form = draft.form().into_iter();
        let form = form.map(|placed| (placed.start(), placed.instance.id));
        assert_eq!(form.collect::<Vec<_>>(), starts);
    }
    assert!(draft.lane(BASS).is_none());

    let song = draft.finish().unwrap();
    for step in 0..320 {
        let holding = song.instances().iter().find(|held| {
            let placed = song.placed(held.id).unwrap();
            placed.covers(step)
        });
        let placed = song.placed_at(step).map(|placed| placed.instance);
        assert_eq!(placed, holding);
    }
}

#[test]
fn an_instance_sets_what_holds_in_it_over_its_section() {
    let d_minor = Key::new(MidiNote::nearest(62), Scale::MINOR);
    let a_minor = Key::new(MidiNote::nearest(57), Scale::MINOR);
    let waltz = TimeSignature::new(3, 4).unwrap();
    let curve = id!(NodeId(7));
    let cutoff = Address::Song(ConductorParam::Feel);
    let pin = |value| Setting::Pin {
        address: cutoff,
        value: Some(value),
    };
    let stand_in = |stand_in| Setting::StandIn {
        node: NOTES,
        stand_in: Some(stand_in),
    };
    let edits = [
        in_verse(Setting::Key(Some(d_minor))),
        in_verse(Setting::TimeSignature(Some(waltz))),
        in_verse(Setting::Harmony(Some(curve))),
        in_verse(pin(0.1)),
        in_verse(stand_in(id!(NodeId(8)))),
        in_second(Setting::Key(Some(a_minor))),
        in_second(pin(0.2)),
        in_second(stand_in(id!(NodeId(9)))),
        Edit::Set {
            param: ContextParam::Conductor {
                at: IN_VERSE,
                param: ConductorParam::Tempo,
            },
            value: Some(90.0),
        },
        Edit::Set {
            param: ContextParam::Conductor {
                at: IN_SECOND,
                param: ConductorParam::Feel,
            },
            value: Some(0.25),
        },
    ];
    let song = edited(&song(), edits).unwrap();
    let (first, second) = (song.placed(FIRST).unwrap(), song.placed(SECOND).unwrap());
    // The first instance sets nothing of its own, so the section's settings hold.
    assert_eq!(first.key(), Some(&d_minor));
    assert_eq!(first.pinned(cutoff), Some(0.1));
    assert_eq!(first.stand_in(NOTES), Some(id!(NodeId(8))));
    assert_eq!(first.feel(), None);
    // What the second sets holds there; what it leaves is the section's.
    assert_eq!(second.key(), Some(&a_minor));
    assert_eq!(second.pinned(cutoff), Some(0.2));
    assert_eq!(second.stand_in(NOTES), Some(id!(NodeId(9))));
    assert_eq!(second.feel(), Some(0.25));
    for placed in [first, second] {
        assert_eq!(placed.time_signature(), Some(waltz));
        assert_eq!(placed.harmony(), Some(curve));
        assert_eq!(placed.tempo().map(|tempo| tempo.as_f32()), Some(90.0));
        assert_eq!(placed.stand_in(curve), None);
    }
}

#[test]
fn a_later_instance_lies_over_an_earlier_one() {
    // A silence of the first instance's own over its whole verse, and a pickup of the
    // chorus that starts four steps before it.
    let verse = SheetRef::Section(VERSE);
    let chorus = SheetRef::Section(CHORUS);
    let song = two_sections([
        (verse, sounding(50, 0, 128)),
        (SheetRef::Instance(FIRST), quiet(51, 0, 128)),
        (chorus, sounding(52, -4, 68)),
    ]);
    assert_eq!(
        showing(&song),
        [
            (0, 124, 51, SheetRef::Instance(FIRST), Some(FIRST)),
            (124, 192, 52, chorus, Some(SECOND)),
        ]
    );
    // A silence lies over what is beneath it as a playing item does.
    let song = two_sections([
        (SheetRef::Instance(FIRST), sounding(60, 0, 128)),
        (chorus, quiet(61, -4, 16)),
    ]);
    assert_eq!(
        showing(&song),
        [
            (0, 124, 60, SheetRef::Instance(FIRST), Some(FIRST)),
            (124, 140, 61, chorus, Some(SECOND)),
        ]
    );
    // A tail of the verse shows again past what the chorus lays over it.
    let song = two_sections([
        (verse, sounding(80, 112, 32)),
        (chorus, sounding(81, 0, 8)),
        (SheetRef::Instance(SECOND), quiet(82, 8, 4)),
    ]);
    assert_eq!(
        showing(&song),
        [
            (112, 128, 80, verse, Some(FIRST)),
            (128, 136, 81, chorus, Some(SECOND)),
            (136, 140, 82, SheetRef::Instance(SECOND), Some(SECOND)),
            (140, 144, 80, verse, Some(FIRST)),
        ]
    );
}

#[test]
fn an_instances_own_sheet_lies_over_its_sections_and_both_over_the_songs() {
    let verse = SheetRef::Section(VERSE);
    let own = SheetRef::Instance(FIRST);
    let on_song = long(70, 0, 192, What::Play(Play::of(NOTES)));
    let song = two_sections([
        (SheetRef::Song, on_song),
        (verse, sounding(71, 0, 128)),
        (own, sounding(72, 16, 16)),
        (own, quiet(73, 48, 16)),
    ]);
    assert_eq!(
        showing(&song),
        [
            (0, 16, 71, verse, Some(FIRST)),
            (16, 32, 72, own, Some(FIRST)),
            (32, 48, 71, verse, Some(FIRST)),
            (48, 64, 73, own, Some(FIRST)),
            (64, 128, 71, verse, Some(FIRST)),
            (128, 192, 70, SheetRef::Song, None),
        ]
    );
    let lay = song.lay(192);
    let at = |step| lay.at(LEAD, step).map(|shown| shown.laid.item().id().get());
    assert_eq!(
        (at(15), at(16), at(63), at(191), at(192)),
        (Some(71), Some(72), Some(73), Some(70), None)
    );
    assert!(lay.lane(BASS).is_empty() && lay.at(BASS, 0).is_none());
    // Everything written over a step, topmost first.
    let over = |step| {
        let laid = lay.over(LEAD, step);
        laid.map(|laid| laid.item().id().get()).collect::<Vec<_>>()
    };
    assert_eq!(over(50), [73, 71, 70]);
    assert_eq!(over(130), [70]);
    assert_eq!(over(192), [0u64; 0]);
    // Nothing shows outside the song.
    assert_eq!(
        song.lay(40).lane(LEAD).last().map(|shown| shown.until),
        Some(40)
    );
    assert!(song.lay(0).lane(LEAD).is_empty());
}

#[test]
fn a_sections_item_lies_once_in_each_instance_of_the_section() {
    let hook = SheetRef::Section(VERSE);
    let edits = [
        Edit::AddLane(lane(LEAD, "Lead")),
        Edit::AddSection(section(VERSE, "Hook", 32)),
        Edit::AddInstance(Instance::new(FIRST, VERSE, 0)),
        Edit::AddInstance(Instance::new(SECOND, VERSE, 32)),
        add(
            SheetRef::Song,
            long(101, 0, 32, What::Play(Play::of(NOTES))),
        ),
        add(
            SheetRef::Song,
            long(102, 32, 32, What::Play(Play::of(NOTES))),
        ),
        add(hook, quiet(500, 0, 16)),
    ];
    let song = edited(&Arrangement::default(), edits).unwrap();
    let lay = song.lay(64);
    let beneath = |step| {
        let mut over = lay.over(LEAD, step);
        let top = over.next().unwrap();
        assert!(top.item().is_silence());
        (
            top.within().unwrap().instance.id,
            over.next().unwrap().item().id().get(),
        )
    };
    // Each instance's silence lies over what the song plays there.
    assert_eq!(beneath(4), (FIRST, 101));
    assert_eq!(beneath(36), (SECOND, 102));

    // Asked for alone, it is seen in the instance named, or in the first to play.
    let seen = |seen_in| {
        let laid = song.laid(item_id(500), seen_in).unwrap();
        (laid.sheet(), laid.origin(), laid.start(), laid.end())
    };
    assert_eq!(seen(Some(SECOND)), (hook, 32, 32, 48));
    assert_eq!(seen(None), (hook, 0, 0, 16));
    assert_eq!(seen(Some(id!(InstanceId(9)))), (hook, 0, 0, 16));
    let on_song = song.laid(item_id(102), Some(SECOND)).unwrap();
    assert_eq!(
        (on_song.sheet(), on_song.origin(), on_song.start()),
        (SheetRef::Song, 0, 32)
    );
    assert!(song.laid(item_id(9), None).is_none());
    // An item of a section no instance places lies nowhere.
    let unplaced = [
        Edit::AddSection(section(CHORUS, "Chorus", 16)),
        add(SheetRef::Section(CHORUS), quiet(600, 0, 16)),
    ];
    let song = edited(&song, unplaced).unwrap();
    assert!(song.laid(item_id(600), None).is_none());
}

#[test]
fn a_laid_item_reads_its_node_on_the_clock_it_names() {
    let play = |phase| {
        let play = Play {
            phase,
            offset: 2,
            ..Play::in_section(NOTES)
        };
        What::Play(play)
    };
    let chorus = SheetRef::Section(CHORUS);
    let song = two_sections([
        (chorus, long(1, -4, 8, play(Phase::Song))),
        (chorus, long(2, 8, 8, play(Phase::Section))),
        (chorus, long(3, 16, 8, play(Phase::Restart))),
        (chorus, quiet(4, 24, 8)),
    ]);
    let laid = |id| song.laid(item_id(id), None).unwrap();
    // The chorus starts at song step 128.
    let pickup = laid(1);
    assert_eq!(
        (pickup.origin(), pickup.start(), pickup.end()),
        (128, 124, 132)
    );
    assert_eq!(pickup.node_time(124), Some(126));
    assert_eq!(
        (
            pickup.step_at(123),
            pickup.step_at(124),
            pickup.step_at(131)
        ),
        (None, Some(0), Some(7))
    );
    assert_eq!(pickup.step_at(132), None);
    assert_eq!(laid(2).node_time(136), Some(10));
    assert_eq!(laid(3).node_time(144), Some(2));
    assert_eq!(laid(3).node_time(147), Some(5));
    assert_eq!(laid(4).node_time(152), None);

    // Placing counts from the sheet's first step.
    let moved = pickup.placing(LEAD, 120, 8).unwrap();
    assert_eq!(
        moved,
        item::Edit::Place {
            lane: LEAD,
            start: -8,
            length: 8
        }
    );
    let song = edited(
        &song,
        [Edit::Item {
            item: item_id(1),
            edit: moved,
        }],
    )
    .unwrap();
    assert_eq!(song.laid(item_id(1), None).unwrap().start(), 120);
}

#[test]
fn sections_and_instances_are_held_in_the_order_of_their_identities_however_given() {
    let (chorus, bridge) = (id!(SectionId(2)), id!(SectionId(3)));
    let placed = |id: InstanceId, of: SectionId, start: u32| Instance::new(id, of, start);
    let made = |sections: Vec<Section>, instances: Vec<Instance>| {
        Arrangement::new(Vec::new(), Sheet::default(), sections, instances)
    };
    let ids = |held: &Contents| {
        let sections = held.sections().iter().map(|section| section.id.get());
        let instances = held.instances().iter().map(|instance| instance.id.get());
        (sections.collect::<Vec<_>>(), instances.collect::<Vec<_>>())
    };

    // Given out of order, each is held in order and found by its identity.
    let sections = vec![section(chorus, "Chorus", 16), section(VERSE, "Verse", 16)];
    let instances = vec![placed(SECOND, VERSE, 16), placed(FIRST, chorus, 0)];
    let song = made(sections, instances).unwrap();
    assert_eq!(ids(&song), (vec![1, 2], vec![1, 2]));
    assert_eq!(song.section(VERSE).map(|held| held.id), Some(VERSE));
    assert_eq!(song.instance(FIRST).map(|held| held.section), Some(chorus));

    // Given twice, it is refused.
    let twice = vec![section(VERSE, "Verse", 16), section(VERSE, "Again", 16)];
    assert_eq!(
        made(twice, Vec::new()),
        Err(Refused::Twice(Part::Section(VERSE)))
    );
    let sections = vec![section(VERSE, "Verse", 16)];
    let twice = vec![placed(FIRST, VERSE, 0), placed(FIRST, VERSE, 16)];
    assert_eq!(
        made(sections, twice),
        Err(Refused::Twice(Part::Instance(FIRST)))
    );

    // Added to a draft below the identities it holds, it takes its place in order.
    let sections = vec![section(bridge, "Bridge", 16)];
    let mut draft = made(sections, vec![placed(SECOND, bridge, 0)])
        .unwrap()
        .draft();
    let added = [
        Edit::AddSection(section(VERSE, "Verse", 16)),
        Edit::AddSection(section(chorus, "Chorus", 16)),
        Edit::AddInstance(placed(FIRST, VERSE, 16)),
    ];
    for edit in added {
        assert_eq!(draft.apply(edit), Ok(()));
    }
    let song = draft.finish().unwrap();
    assert_eq!(ids(&song), (vec![1, 2, 3], vec![1, 2]));
    assert_eq!(song.section(chorus).map(|held| held.id), Some(chorus));
    assert_eq!(song.instance(FIRST).map(|held| held.start), Some(16));
}

/// Items, each with the sheet it is written on.
type OnSheets = Vec<(ItemId, SheetRef)>;

/// Each item the sheets hold, with the sheet it is written on, as a search of every
/// sheet finds them, and as the arrangement finds each by its identity.
fn found(held: &Contents) -> (OnSheets, OnSheets) {
    let mut searched: Vec<_> = held.items().map(|(at, item)| (item.id(), at)).collect();
    searched.sort_unstable_by_key(|(id, _)| *id);
    let by_identity = searched.iter().filter_map(|&(id, _)| {
        let (at, item) = held.item(id)?;
        Some((item.id(), at))
    });
    (searched.clone(), by_identity.collect())
}

#[test]
fn an_item_is_found_on_the_sheet_it_is_written_on_through_every_change() {
    let chorus = id!(SectionId(2));
    let third = id!(InstanceId(3));
    let mut with_items = section(chorus, "Chorus", 32);
    with_items.sheet = Sheet::new(vec![plays(10, BASS, 0), silence(11, LEAD, 4)]).unwrap();
    let mut placed = Instance::new(third, chorus, 128);
    placed.sheet = Sheet::new(vec![silence(12, BASS, 8)]).unwrap();
    let edits = [
        Edit::AddSection(with_items),
        Edit::AddInstance(placed),
        add(SheetRef::Instance(FIRST), plays(13, BASS, 32)),
        Edit::Item {
            item: item_id(13),
            edit: item::Edit::Place {
                lane: BASS,
                start: 40,
                length: 16,
            },
        },
        Edit::RemoveItem(item_id(1)),
        Edit::RemoveLane(LEAD),
        Edit::RemoveInstance(SECOND),
        Edit::RemoveSection(chorus),
        add(SheetRef::Song, plays(11, BASS, 512)),
    ];
    let mut draft = song().draft();
    for edit in edits {
        assert_eq!(draft.apply(edit.clone()), Ok(()), "{edit:?}");
        let (searched, by_identity) = found(&draft);
        assert_eq!(by_identity, searched, "after {edit:?}");
    }
    let song = draft.finish().unwrap();
    let (searched, by_identity) = found(&song);
    assert_eq!(by_identity, searched);
    assert_eq!(
        searched,
        [
            (item_id(11), SheetRef::Song),
            (item_id(13), SheetRef::Instance(FIRST)),
        ]
    );
    for gone in [1, 2, 3, 10, 12] {
        assert_eq!(song.item(item_id(gone)), None);
    }

    // A section or an instance whose sheet holds an item written elsewhere is refused
    // as it comes, as an item written twice is.
    let mut again = section(chorus, "Chorus", 32);
    again.sheet = Sheet::new(vec![silence(13, BASS, 0)]).unwrap();
    assert_eq!(
        song.draft().apply(Edit::AddSection(again)),
        Err(Refused::Twice(Part::Item(item_id(13))))
    );
    let mut again = Instance::new(third, VERSE, 128);
    again.sheet = Sheet::new(vec![silence(11, BASS, 0)]).unwrap();
    assert_eq!(
        song.draft().apply(Edit::AddInstance(again)),
        Err(Refused::Twice(Part::Item(item_id(11))))
    );
}
