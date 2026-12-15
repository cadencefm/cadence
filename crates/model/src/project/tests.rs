use super::*;

mod addresses;
mod controls;
mod finish;
mod grows;
mod let_go;
mod shapes;
use crate::arrangement::item::{Item, Play, What};
use crate::arrangement::lane::{self, Lane, LaneName, Launch};
use crate::arrangement::section::{self, Instance, Section, SectionName, Setting};
use crate::material::kind::Need;
use crate::material::node::{Body, Node, NodeName};
use crate::material::transform::Transform;
use crate::modulation::Modulation;
use cadence_id::{id, InstanceId, ModulatorId, SectionId};
use cadence_music::curve::{Point, ValueMode};
use cadence_music::key::Key;
use cadence_music::note::Note;
use cadence_music::scale::Scale;
use cadence_music::tempo::BarCount;
use cadence_music::time::TimeSignature;
use cadence_notation::name;
use cadence_notation::note::MidiNote;
use cadence_sound::instrument::Instrument;
use cadence_sound::mixer::{
    EffectDevice, EffectEdit, EffectKind, EffectKindTag, MixerName, ModKindTag, Modulator,
    ModulatorEdit, Rack, StripRef,
};

const SYNTH: RackId = id!(RackId(1));
const BUS: RackId = id!(RackId(2));
const BASS: LaneId = id!(LaneId(1));
const NOTES: NodeId = id!(NodeId(1));
const RHYTHM: NodeId = id!(NodeId(2));
const DEGREES: NodeId = id!(NodeId(3));
const OTHER_NOTES: NodeId = id!(NodeId(4));
const VERSE: SectionId = id!(SectionId(1));
const FIRST: InstanceId = id!(InstanceId(1));

fn named(id: NodeId, name: NodeName, body: Body) -> Node {
    Node::new(id, Some(name), body).unwrap()
}

fn unnamed(id: NodeId, body: Body) -> Node {
    Node::new(id, None, body).unwrap()
}

fn notes(length_steps: u32) -> Body {
    Body::Notes {
        length_steps,
        written: [(0, Note::degree(0))].into_iter().collect(),
    }
}

fn curve(unit: ValueUnit, mode: ValueMode, period: u32, value: f32) -> Body {
    Body::Values {
        unit,
        period,
        mode,
        points: vec![Point { step: 0, value }],
    }
}

fn apply(transform: Transform, main: NodeId) -> Body {
    Body::Apply {
        transform,
        bypassed: false,
        main,
        sides: Vec::new(),
    }
}

fn plays(id: u64, start: i32, node: NodeId) -> Item {
    let play = What::Play(Play::of(node));
    Item::new(ItemId::new(id).unwrap(), BASS, start, 16, play).unwrap()
}

fn add(node: Node) -> Edit {
    nodes::Edit::Add(node).into()
}

fn redefine(node: NodeId, body: Body) -> Edit {
    let edit = node::Edit::Redefine(body);
    nodes::Edit::Node { node, edit }.into()
}

fn write(at: SheetRef, item: Item) -> Edit {
    arrangement::Edit::AddItem { at, item }.into()
}

fn on_bass(edit: lane::Edit) -> Edit {
    arrangement::Edit::Lane { lane: BASS, edit }.into()
}

const IN_VERSE: SettingsRef = SettingsRef::Section(VERSE);
const IN_FIRST: SettingsRef = SettingsRef::Instance(FIRST);

fn in_verse(setting: Setting) -> Edit {
    let at = IN_VERSE;
    arrangement::Edit::Setting { at, setting }.into()
}

fn in_first(setting: Setting) -> Edit {
    let at = IN_FIRST;
    arrangement::Edit::Setting { at, setting }.into()
}

fn stand_in(node: NodeId, stand_in: NodeId) -> Setting {
    let stand_in = Some(stand_in);
    Setting::StandIn { node, stand_in }
}

/// A filter on the bus that follows a node.
fn following(effect: EffectId, node: NodeId) -> [Edit; 2] {
    let name = MixerName::new("Sweep").unwrap();
    let device = EffectDevice::of(effect, name, EffectKindTag::Filter);
    let EffectKind::Filter(mut filter) = *device.kind() else {
        unreachable!("a filter was asked for");
    };
    filter.env_node_id = Some(node);
    let add = mixer::Edit::AddEffect {
        strip: StripRef::Rack(BUS),
        effect: device,
        slot: None,
    };
    let follow = mixer::Edit::Effect {
        effect,
        edit: EffectEdit::Settings(EffectKind::Filter(filter)),
    };
    [add.into(), follow.into()]
}

/// A modulator on the master that starts over at a lane's notes.
fn started_by(modulator: ModulatorId, lane: LaneId) -> [Edit; 2] {
    let strip = StripRef::Master;
    let name = MixerName::new("Wobble").unwrap();
    let add = mixer::Edit::AddModulator {
        strip,
        modulator: Modulator::of(modulator, name, ModKindTag::Lfo),
    };
    let start = mixer::Edit::Modulator {
        strip,
        modulator,
        edit: ModulatorEdit::Trigger(Some(lane)),
    };
    [add.into(), start.into()]
}

/// Sixteen bars of common time: a synth and a bus, one lane playing the synth, four
/// named nodes, a 64-step verse at the start, and one item on the song.
fn song() -> Project {
    let synth = Rack::playing(SYNTH, name!("Synth"), Instrument::default_synth());
    let rhythm = Body::Rhythm {
        steps: vec![true, false],
    };
    let degrees = curve(ValueUnit::Degrees, ValueMode::Hold, 8, 2.0);
    let edits = [
        add(named(NOTES, name!("Notes"), notes(16))),
        add(named(RHYTHM, name!("Rhythm"), rhythm)),
        add(named(DEGREES, name!("Degrees"), degrees)),
        add(named(OTHER_NOTES, name!("Other notes"), notes(32))),
        mixer::Edit::AddRack(synth).into(),
        mixer::Edit::AddRack(Rack::empty(BUS, name!("Bus"))).into(),
        arrangement::Edit::AddLane(Lane::new(BASS, LaneName::new("Bass").unwrap(), SYNTH)).into(),
        arrangement::Edit::AddSection(Section::new(VERSE, SectionName::new("Verse").unwrap(), 64))
            .into(),
        arrangement::Edit::AddInstance(Instance::new(FIRST, VERSE, 0)).into(),
        write(SheetRef::Song, plays(1, 64, NOTES)),
    ];
    Project::titled(name!("Afterglow")).edited(edits).unwrap()
}

/// What changes to the song are refused for, by a change or when the draft finishes.
fn refused(edits: impl IntoIterator<Item = Edit>) -> Option<Refused> {
    song().edited(edits).err()
}

#[test]
fn a_project_is_its_parts_whole_together() {
    let song = song();
    assert_eq!(song.parts().steps(), 256);
    assert!(song.parts().bar_map().is_uniform());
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
    assert_eq!(refused([]), None);
    assert_eq!(song.draft().finish().as_ref(), Ok(&song));
}

#[test]
fn a_change_goes_to_the_part_it_names_and_a_refused_one_changes_nothing() {
    let song = song();
    let mut draft = song.draft();
    let nowhere = id!(NodeId(9));
    let refusals: [(Edit, Refused); 6] = [
        (
            song::Edit::Tempo(f32::NAN).into(),
            Refused::Song(song::Refused {
                param: ConductorParam::Tempo,
                why: cadence_notation::spec::Refusal::NotFinite,
            }),
        ),
        (
            nodes::Edit::Remove(nowhere).into(),
            Refused::Nodes(nodes::Refused::Absent(nowhere)),
        ),
        (
            mixer::Edit::RemoveRack(id!(RackId(9))).into(),
            Refused::Mixer(mixer::Refused::NoRack(id!(RackId(9)))),
        ),
        (
            arrangement::Edit::RemoveLane(id!(LaneId(9))).into(),
            Refused::Arrangement(arrangement::Refused::Absent(Part::Lane(id!(LaneId(9))))),
        ),
        (
            modulation::Edit::Remove(id!(ModulationId(9))).into(),
            Refused::Modulations(modulation::Refused::Absent(id!(ModulationId(9)))),
        ),
        (
            macros::Edit::Remove(MacroSlot::ALL[0]).into(),
            Refused::Macros(macros::Refused::Empty),
        ),
    ];
    for (edit, refused) in refusals {
        assert_eq!(draft.apply(edit), Err(refused));
    }
    assert_eq!(draft, song.draft());

    // The changes made before a refused one stand in the draft, and in no project.
    assert_eq!(draft.apply(song::Edit::Tempo(90.0).into()), Ok(()));
    assert_eq!(draft.parts().song.tempo.as_f32(), 90.0);
    let both = [
        song::Edit::Tempo(90.0).into(),
        nodes::Edit::Remove(nowhere).into(),
    ];
    assert!(song.edited(both).is_err());
    assert_eq!(song.song().tempo.as_f32(), 128.0);
}

#[test]
fn a_part_that_is_not_whole_in_itself_keeps_the_draft_from_finishing() {
    let round = redefine(NOTES, apply(Transform::Reverse, NOTES));
    assert_eq!(
        refused([round]),
        Some(Refused::Nodes(nodes::Refused::Mistyped(Mistyped::Cycle(
            NOTES
        ))))
    );
    assert!(matches!(
        refused([write(SheetRef::Song, plays(2, -4, NOTES))]),
        Some(Refused::Arrangement(arrangement::Refused::OnSong { .. }))
    ));
}

#[test]
fn a_lane_plays_a_rack_that_can_be_played() {
    let on = |rack| refused([on_bass(lane::Edit::Rack(rack))]);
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
        refused([mixer::Edit::RemoveRack(SYNTH).into()]),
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
        refused([write(SheetRef::Song, plays(2, 96, RHYTHM))]),
        Some(Refused::NotNotes {
            node: RHYTHM,
            by: Player::Item(item)
        })
    );
    let gone = id!(NodeId(9));
    assert_eq!(
        refused([write(SheetRef::Section(VERSE), plays(2, 0, gone))]),
        Some(Refused::NoNode(gone))
    );
    let launching = |node| refused([on_bass(lane::Edit::Launch(Launch::of(node)))]);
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
    let of_song = |node| refused([song::Edit::Harmony(Some(node)).into()]);
    assert_eq!(of_song(DEGREES), None);
    assert_eq!(
        of_song(NOTES),
        Some(Refused::Harmony {
            at: SheetRef::Song,
            node: NOTES
        })
    );
    let of_verse = |node| refused([in_verse(Setting::Harmony(Some(node)))]);
    assert_eq!(of_verse(DEGREES), None);
    assert_eq!(
        of_verse(RHYTHM),
        Some(Refused::Harmony {
            at: SheetRef::Section(VERSE),
            node: RHYTHM
        })
    );
}

#[test]
fn a_harmony_is_a_node_that_is_there() {
    // The song's, a section's and an instance's.
    let harmonies: [fn(Option<NodeId>) -> Edit; 3] = [
        |node| song::Edit::Harmony(node).into(),
        |node| in_verse(Setting::Harmony(node)),
        |node| in_first(Setting::Harmony(node)),
    ];
    let gone = id!(NodeId(9));
    let take_away = || -> Edit { nodes::Edit::Remove(DEGREES).into() };
    for harmony in harmonies {
        assert_eq!(refused([harmony(Some(gone))]), Some(Refused::NoNode(gone)));
        // The node a harmony names is not taken away from under it.
        let named = harmony(Some(DEGREES));
        assert_eq!(
            refused([named.clone(), take_away()]),
            Some(Refused::NoNode(DEGREES))
        );
        assert_eq!(refused([named, harmony(None), take_away()]), None);
    }
}

#[test]
fn everything_fits_inside_the_song() {
    let ends = |start| refused([write(SheetRef::Song, plays(2, start, NOTES))]);
    assert_eq!(ends(240), None);
    assert_eq!(
        ends(241),
        Some(Refused::PastEnd(Part::Item(ItemId::new(2).unwrap())))
    );
    let second = id!(InstanceId(2));
    let placed = |start| {
        let instance = Instance::new(second, VERSE, start);
        refused([arrangement::Edit::AddInstance(instance).into()])
    };
    assert_eq!(placed(192), None);
    assert_eq!(placed(193), Some(Refused::PastEnd(Part::Instance(second))));
    let two_bars = song::Edit::Bars(BarCount::new(2).unwrap());
    assert_eq!(
        refused([two_bars.into()]),
        Some(Refused::PastEnd(Part::Section(VERSE)))
    );
}

#[test]
fn a_section_in_another_meter_changes_where_the_song_ends() {
    let seven_eight = TimeSignature::new(7, 8).unwrap();
    let shorter = arrangement::Edit::Section {
        section: VERSE,
        edit: section::Edit::Length(56),
    };
    let edits = [
        in_verse(Setting::TimeSignature(Some(seven_eight))),
        shorter.into(),
    ];
    let song = song().edited(edits).unwrap();
    assert!(!song.parts().bar_map().is_uniform());
    assert_eq!(song.parts().bar_map().bar_start(4), 56);
    assert_eq!(song.parts().steps(), 56 + 12 * 16);
}

#[test]
fn a_stand_in_is_of_the_kind_it_stands_in_for_and_leaves_a_graph() {
    let standing = |node, other| refused([in_verse(stand_in(node, other))]);
    let at = IN_VERSE;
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

    let round = refused([
        redefine(OTHER_NOTES, apply(Transform::Reverse, NOTES)),
        in_first(stand_in(NOTES, OTHER_NOTES)),
    ]);
    // The node that reads the one it stands in for reads itself.
    assert_eq!(
        round,
        Some(Refused::StoodIn {
            at: IN_FIRST,
            why: Mistyped::Cycle(OTHER_NOTES)
        })
    );
}

#[test]
fn a_chain_of_stand_ins_holds_as_many_as_thirty_two() {
    // The notes, stood in for by the first of a chain of phrases, each stood in for by
    // the next.
    let chained = |links: u64| {
        let phrase = |at: u64| NodeId::new(100 + at).unwrap();
        let name = |at: u64| NodeName::new(&format!("Phrase {at}")).unwrap();
        let phrases = (1..=links).map(|at| add(named(phrase(at), name(at), notes(16))));
        let mut stand_ins = vec![in_verse(stand_in(NOTES, phrase(1)))];
        let next = |at: u64| in_verse(stand_in(phrase(at), phrase(at + 1)));
        stand_ins.extend((1..links).map(next));
        refused(phrases.chain(stand_ins))
    };
    assert_eq!(nodes::MAX_CHAIN, 32);
    assert_eq!(chained(32), None);
    let long = Refused::StoodIn {
        at: IN_VERSE,
        why: Mistyped::LongChain,
    };
    assert_eq!(chained(33), Some(long));
}

/// A phrase of half a bar, a variation of the notes at the thirteenth step, and another
/// phrase of a bar.
fn varied() -> [Edit; 3] {
    let changes = [(12, &[][..])].into_iter().collect();
    let variation = Body::Variation {
        base: NOTES,
        changes,
    };
    [
        add(named(SHORT, name!("Short"), notes(8))),
        add(named(VARIED, name!("Varied"), variation)),
        add(named(BAR, name!("Bar"), notes(16))),
    ]
}

const SHORT: NodeId = id!(NodeId(5));
const VARIED: NodeId = id!(NodeId(6));
const BAR: NodeId = id!(NodeId(7));

#[test]
fn a_variation_is_refused_where_it_is_read_past_the_end_of_what_it_varies() {
    let refused_with = |settings: &[Edit]| refused(varied().into_iter().chain(settings.to_vec()));
    let past_end = |at| Refused::StoodIn {
        at,
        why: Mistyped::StepOutside {
            node: VARIED,
            step: 12,
        },
    };
    let shorter = in_verse(stand_in(NOTES, SHORT));
    assert_eq!(
        refused_with(std::slice::from_ref(&shorter)),
        Some(past_end(IN_VERSE))
    );
    // Where another phrase is read in place of the variation, nothing reads past the
    // end of the shorter phrase.
    let instead = in_verse(stand_in(VARIED, BAR));
    assert_eq!(refused_with(&[shorter, instead]), None);
}

#[test]
fn an_instance_reads_its_own_stand_in_for_a_node_its_section_stands_another_in_for() {
    let refused_with = |settings: &[Edit]| refused(varied().into_iter().chain(settings.to_vec()));
    let past_end = Refused::StoodIn {
        at: IN_FIRST,
        why: Mistyped::StepOutside {
            node: VARIED,
            step: 12,
        },
    };
    let bar = in_verse(stand_in(NOTES, BAR));
    let shorter = in_first(stand_in(NOTES, SHORT));
    assert_eq!(refused_with(&[bar.clone(), shorter]), Some(past_end));
    // The section reads the shorter phrase where nothing reads past its end, and the
    // instance reads a longer one in its place.
    let shorter = in_verse(stand_in(NOTES, SHORT));
    let instead = in_verse(stand_in(VARIED, BAR));
    let longer = in_first(stand_in(NOTES, OTHER_NOTES));
    assert_eq!(refused_with(&[shorter, instead, longer]), None);
    let alike = in_first(stand_in(NOTES, BAR));
    assert_eq!(refused_with(&[bar, alike]), None);
}

#[test]
fn the_mixer_follows_lanes_and_nodes_that_are_there() {
    let wobble = id!(ModulatorId(1));
    let nowhere = id!(LaneId(9));
    assert_eq!(refused(started_by(wobble, BASS)), None);
    assert_eq!(
        refused(started_by(wobble, nowhere)),
        Some(Refused::NoLane(nowhere))
    );

    let sweep = id!(EffectId(1));
    assert_eq!(refused(following(sweep, RHYTHM)), None);
    assert_eq!(
        refused(following(sweep, DEGREES)),
        Some(Refused::FilterFollows {
            effect: sweep,
            node: DEGREES
        })
    );
    let gone = id!(NodeId(9));
    assert_eq!(refused(following(sweep, gone)), Some(Refused::NoNode(gone)));
}

#[test]
fn a_lane_or_a_node_taken_away_takes_what_followed_it() {
    let wobble = id!(ModulatorId(1));
    let mut edits = Vec::from(started_by(wobble, BASS));
    edits.push(in_verse(stand_in(OTHER_NOTES, NOTES)));
    let song = song().edited(edits).unwrap();

    let without_lane = song.edited([arrangement::Edit::RemoveLane(BASS).into()]);
    let without_lane = without_lane.unwrap();
    assert_eq!(
        without_lane.mixer().master().modulators()[0].trigger_lane(),
        None
    );
    assert_eq!(without_lane.arrangement().items().count(), 0);

    // What still plays a node, or stands another in for it, keeps the draft it was
    // taken from from finishing, and is kept when it is put back.
    assert_eq!(
        song.edited([nodes::Edit::Remove(NOTES).into()]).err(),
        Some(Refused::NoNode(NOTES))
    );
    let removed = nodes::Edit::Remove(OTHER_NOTES).into();
    assert_eq!(
        song.edited([removed]).err(),
        Some(Refused::NoNode(OTHER_NOTES))
    );
    let other = song.nodes().get(OTHER_NOTES).unwrap().clone();
    let put_back = song.edited([nodes::Edit::Remove(OTHER_NOTES).into(), add(other)]);
    assert_eq!(put_back.as_ref(), Ok(&song));
}

#[test]
fn a_node_with_no_name_is_checked_and_a_project_holds_none_that_nothing_reads() {
    let (loose, gone) = (id!(NodeId(9)), id!(NodeId(20)));
    let reversed = unnamed(loose, apply(Transform::Reverse, NOTES));
    // Finishing a draft does not keep it when nothing reads it.
    let dropped = song().edited([add(reversed.clone())]).unwrap();
    assert_eq!(dropped, song());
    // It is checked all the same.
    let reading_none = unnamed(loose, apply(Transform::Reverse, gone));
    assert!(matches!(
        refused([add(reading_none)]),
        Some(Refused::Nodes(_))
    ));
    // A project made whole refuses one that nothing reads, and holds one that is read.
    let whole = song();
    let parts = whole.parts();
    let made = |nodes: Nodes, arrangement: Arrangement| {
        let song = song();
        let parts = song.parts();
        Project::new(
            parts.song.clone(),
            nodes,
            parts.mixer.clone(),
            arrangement,
            parts.modulations.clone(),
            parts.macros.clone(),
        )
    };
    let with_loose = || {
        let mut held: Vec<Node> = parts.nodes.iter().cloned().collect();
        held.push(reversed.clone());
        Nodes::new(held).unwrap()
    };
    let arranged = song().arrangement().clone();
    assert_eq!(
        made(with_loose(), arranged.clone()),
        Err(Refused::Unread(loose))
    );
    let mut playing = arranged.draft();
    let item = plays(2, 128, loose);
    let at = SheetRef::Song;
    playing
        .apply(arrangement::Edit::AddItem { at, item })
        .unwrap();
    assert!(made(with_loose(), playing.finish().unwrap()).is_ok());
}

#[test]
fn a_stage_is_read_wherever_its_input_was() {
    let (curve_id, stage, third) = (id!(NodeId(5)), id!(NodeId(6)), id!(NodeId(7)));
    let (sweep, rise) = (id!(EffectId(1)), id!(ModulationId(1)));
    let share = curve(ValueUnit::Normalized, ValueMode::Ramp, 16, 0.5);
    let tempo: Target = Address::Song(ConductorParam::Tempo).into();
    let rising = Modulation {
        id: rise,
        name: name!("Rise"),
        target: tempo,
        node: curve_id,
    };
    let mut edits = vec![
        add(named(curve_id, name!("Share"), share)),
        add(named(third, name!("Third"), notes(16))),
        modulation::Edit::Add(rising).into(),
        song::Edit::Harmony(Some(DEGREES)).into(),
        on_bass(lane::Edit::Launch(Launch::of(NOTES))),
        in_verse(stand_in(OTHER_NOTES, NOTES)),
        in_first(stand_in(NOTES, third)),
    ];
    edits.extend(following(sweep, curve_id));
    let song = song().edited(edits).unwrap();

    // A stage after the notes: the item, the launch slot and the stand-in read it.
    let lifted = unnamed(stage, apply(Transform::Transpose { semitones: 12 }, NOTES));
    let staged = song.edited([nodes::Edit::InsertStage(lifted).into()]);
    let staged = staged.unwrap();
    let arrangement = staged.arrangement();
    let (_, item) = arrangement.item(ItemId::new(1).unwrap()).unwrap();
    assert_eq!(item.play().unwrap().node, stage);
    assert_eq!(arrangement.lane(BASS).unwrap().launch, [Launch::of(stage)]);
    let verse = arrangement.section(VERSE).unwrap();
    assert_eq!(verse.settings.stand_ins.get(OTHER_NOTES), Some(stage));
    // The notes are still what is stood in for.
    let first = arrangement.instance(FIRST).unwrap();
    assert_eq!(first.settings.stand_ins.get(NOTES), Some(third));
    assert!(!staged.parts().reads().any(|read| read == NOTES));
    assert_eq!(staged.nodes().readers(NOTES).count(), 1);

    // A stage after the share: the modulation and the filter follow it.
    let slowed = unnamed(stage, apply(Transform::Reverse, curve_id));
    let staged = song.edited([nodes::Edit::InsertStage(slowed).into()]);
    let staged = staged.unwrap();
    assert_eq!(staged.modulations().get(rise).unwrap().node, stage);
    assert_eq!(
        staged.mixer().followed().collect::<Vec<_>>(),
        [(sweep, stage)]
    );

    // A stage after the harmony, and one after the node a launch waits for.
    let waits = Boundary::Cycle { node: DEGREES };
    let timing = crate::timing::LiveTiming {
        launch: waits,
        ..song.song().timing
    };
    let turned = unnamed(stage, apply(Transform::Reverse, DEGREES));
    let staged = song.edited([
        song::Edit::Timing(timing).into(),
        nodes::Edit::InsertStage(turned).into(),
    ]);
    let staged = staged.unwrap();
    assert_eq!(staged.song().harmony, Some(stage));
    assert_eq!(staged.song().timing.launch, Boundary::Cycle { node: stage });

    // A stage that is not what its readers need keeps the draft from finishing.
    let thinned = Transform::Chance {
        probability: 0.5,
        seed: 1,
    };
    let rhythm_after_curve = unnamed(stage, apply(thinned, curve_id));
    assert_eq!(
        song.edited([nodes::Edit::InsertStage(rhythm_after_curve).into()])
            .err(),
        Some(Refused::Nodes(nodes::Refused::Mistyped(Mistyped::Lacks {
            node: stage,
            need: Need::Occurrences,
            kind: Kind::Values(ValueUnit::Normalized)
        })))
    );
}

#[test]
fn a_node_with_no_name_is_kept_while_something_reads_it() {
    let (lifted, turned, loose) = (id!(NodeId(5)), id!(NodeId(6)), id!(NodeId(7)));
    let chain = [
        add(unnamed(
            lifted,
            apply(Transform::Transpose { semitones: 7 }, NOTES),
        )),
        add(unnamed(turned, apply(Transform::Reverse, lifted))),
        add(unnamed(loose, notes(8))),
        write(SheetRef::Song, plays(2, 96, turned)),
    ];
    let song = song().edited(chain).unwrap();
    let held = |song: &Project| {
        let mut ids: Vec<_> = song.nodes().iter().map(Node::id).collect();
        ids.sort();
        ids
    };
    // What nothing read was never kept; what the item plays is, with what that reads.
    assert_eq!(
        held(&song),
        [NOTES, RHYTHM, DEGREES, OTHER_NOTES, lifted, turned]
    );

    // With the item go the node it played and the one that node read, and what turned
    // or held a setting of either.
    let semitones = Address::Node {
        node: lifted,
        param: crate::material::transform::NodeParam::Transpose,
    };
    let slot = MacroSlot::ALL[0];
    let sweep = macros::Binding::new(semitones.into(), 0.0, 1.0).unwrap();
    let driven = [
        macros::Edit::Add {
            slot,
            held: macros::Macro::new(name!("Sweep")),
        }
        .into(),
        macros::Edit::Bind {
            slot,
            binding: sweep,
        }
        .into(),
        in_verse(Setting::Pin {
            address: semitones,
            value: Some(12.0),
        }),
    ];
    let song = song.edited(driven).unwrap();
    assert_eq!(song.parts().drivers(semitones.into()).count(), 2);
    let item = ItemId::new(2).unwrap();
    let without = song.edited([arrangement::Edit::RemoveItem(item).into()]);
    let without = without.unwrap();
    assert_eq!(held(&without), [NOTES, RHYTHM, DEGREES, OTHER_NOTES]);
    assert_eq!(without.parts().driven().count(), 0);

    // A node that only stands in is read; one only stood in for is not, and what
    // stood in for it goes with it.
    let (stood_in_for, standing) = (id!(NodeId(8)), id!(NodeId(9)));
    let pair = [
        add(unnamed(stood_in_for, notes(4))),
        add(unnamed(standing, notes(4))),
        in_verse(stand_in(stood_in_for, standing)),
    ];
    let song = without.edited(pair).unwrap();
    assert_eq!(held(&song), [NOTES, RHYTHM, DEGREES, OTHER_NOTES]);
    assert!(song
        .arrangement()
        .section(VERSE)
        .unwrap()
        .settings
        .stand_ins
        .is_empty());
    let kept = [
        add(unnamed(standing, notes(4))),
        in_verse(stand_in(NOTES, standing)),
    ];
    let song = song.edited(kept).unwrap();
    assert!(song.nodes().contains(standing));

    // A name keeps a node whether or not anything reads it.
    let name = node::Edit::Rename(Some(name!("Fill")));
    let edits = [
        nodes::Edit::Node {
            node: standing,
            edit: name,
        }
        .into(),
        in_verse(Setting::StandIn {
            node: NOTES,
            stand_in: None,
        }),
    ];
    assert!(song.edited(edits).unwrap().nodes().contains(standing));
}

#[test]
fn a_node_with_no_name_is_kept_by_each_thing_outside_the_graph_that_reads_it() {
    let node = |number| NodeId::new(number).unwrap();
    let (launched, harmony, verse_harmony, first_harmony) = (node(5), node(6), node(7), node(8));
    let (share, cycle, followed) = (node(9), node(10), node(11));
    let (verse_notes, first_notes) = (node(12), node(13));
    let (rise, sweep) = (id!(ModulationId(1)), id!(EffectId(1)));
    let (verse_item, first_item) = (ItemId::new(2).unwrap(), ItemId::new(3).unwrap());
    let degrees = || curve(ValueUnit::Degrees, ValueMode::Hold, 4, 2.0);
    let rhythm = || Body::Rhythm {
        steps: vec![true, false, false, false],
    };
    let timing = song().song().timing;
    let waiting_for = |launch: Boundary| -> Edit {
        song::Edit::Timing(crate::timing::LiveTiming { launch, ..timing }).into()
    };
    let rising = Modulation {
        id: rise,
        name: name!("Rise"),
        target: Address::Song(ConductorParam::Tempo).into(),
        node: share,
    };

    let mut edits = vec![
        add(unnamed(launched, notes(4))),
        add(unnamed(harmony, degrees())),
        add(unnamed(verse_harmony, degrees())),
        add(unnamed(first_harmony, degrees())),
        add(unnamed(
            share,
            curve(ValueUnit::Normalized, ValueMode::Hold, 4, 0.5),
        )),
        add(unnamed(cycle, rhythm())),
        add(unnamed(followed, rhythm())),
        add(unnamed(verse_notes, notes(4))),
        add(unnamed(first_notes, notes(4))),
        on_bass(lane::Edit::Launch(Launch::of(launched))),
        song::Edit::Harmony(Some(harmony)).into(),
        in_verse(Setting::Harmony(Some(verse_harmony))),
        in_first(Setting::Harmony(Some(first_harmony))),
        modulation::Edit::Add(rising).into(),
        waiting_for(Boundary::Cycle { node: cycle }),
        write(SheetRef::Section(VERSE), plays(2, 0, verse_notes)),
        write(SheetRef::Instance(FIRST), plays(3, 16, first_notes)),
    ];
    edits.extend(following(sweep, followed));
    let song = song().edited(edits).unwrap();

    // Each node, and the change that has the one thing reading it let go: a launch
    // slot, the harmony of the song, of a section and of an instance, a modulation,
    // the launch that waits for it, a filter, and an item of a section and of an
    // instance.
    let let_go: [(NodeId, Edit); 9] = [
        (launched, on_bass(lane::Edit::Unlaunch(launched))),
        (harmony, song::Edit::Harmony(None).into()),
        (verse_harmony, in_verse(Setting::Harmony(None))),
        (first_harmony, in_first(Setting::Harmony(None))),
        (share, modulation::Edit::Remove(rise).into()),
        (cycle, waiting_for(timing.launch)),
        (followed, mixer::Edit::RemoveEffect(sweep).into()),
        (
            verse_notes,
            arrangement::Edit::RemoveItem(verse_item).into(),
        ),
        (
            first_notes,
            arrangement::Edit::RemoveItem(first_item).into(),
        ),
    ];
    let read: Vec<_> = let_go.iter().map(|(node, _)| *node).collect();
    let kept = |song: &Project| {
        let kept = read.iter().filter(|node| song.nodes().contains(**node));
        kept.copied().collect::<Vec<_>>()
    };
    assert_eq!(kept(&song), read);
    for (node, edit) in let_go {
        let without = song.edited([edit]).unwrap();
        let others = read.iter().filter(|other| **other != node);
        assert_eq!(
            kept(&without),
            others.copied().collect::<Vec<_>>(),
            "{node:?}"
        );
    }
}

#[test]
fn what_goes_with_a_node_takes_with_it_what_was_read_only_to_move_it() {
    // An item plays the notes through a stage that lifts them; a modulation moves how
    // far, by a curve nothing else reads.
    let (lifted, depth) = (id!(NodeId(5)), id!(NodeId(6)));
    let item = ItemId::new(2).unwrap();
    let rising = Modulation {
        id: id!(ModulationId(1)),
        name: name!("Rise"),
        target: Address::Node {
            node: lifted,
            param: crate::material::transform::NodeParam::Transpose,
        }
        .into(),
        node: depth,
    };
    let lift = apply(Transform::Transpose { semitones: 0 }, NOTES);
    let shape = curve(ValueUnit::Normalized, ValueMode::Hold, 4, 0.5);
    let song = song().edited([
        add(unnamed(lifted, lift)),
        add(unnamed(depth, shape)),
        write(SheetRef::Song, plays(2, 96, lifted)),
        modulation::Edit::Add(rising).into(),
    ]);
    let song = song.unwrap();
    assert!(song.nodes().contains(lifted) && song.nodes().contains(depth));
    assert_eq!(
        song.parts().reads().filter(|node| *node == depth).count(),
        1
    );

    // With the item goes the stage, with the stage the modulation of its setting, and
    // with the modulation the curve.
    let without = song.edited([arrangement::Edit::RemoveItem(item).into()]);
    let without = without.unwrap();
    assert!(!without.nodes().contains(lifted));
    assert!(!without.nodes().contains(depth));
    assert_eq!(without.parts().driven().count(), 0);
    assert_eq!(without.draft().finish().as_ref(), Ok(&without));
}

#[test]
fn a_node_with_no_name_that_two_read_is_kept_until_the_last_lets_go() {
    let shared = id!(NodeId(5));
    let (second, third) = (ItemId::new(2).unwrap(), ItemId::new(3).unwrap());
    let twice = [
        add(unnamed(shared, notes(4))),
        write(SheetRef::Song, plays(2, 96, shared)),
        write(SheetRef::Song, plays(3, 128, shared)),
    ];
    let song = song().edited(twice).unwrap();
    let once = song.edited([arrangement::Edit::RemoveItem(second).into()]);
    let once = once.unwrap();
    assert!(once.nodes().contains(shared));
    let never = once.edited([arrangement::Edit::RemoveItem(third).into()]);
    assert!(!never.unwrap().nodes().contains(shared));
}

#[test]
fn a_node_whose_name_is_taken_away_is_kept_only_while_something_reads_it() {
    let unname = |node: NodeId| -> Edit {
        let edit = node::Edit::Rename(None);
        nodes::Edit::Node { node, edit }.into()
    };
    // The song's item plays the notes, and nothing reads the rhythm.
    let song = song().edited([unname(NOTES), unname(RHYTHM)]).unwrap();
    assert_eq!(song.nodes().get(NOTES).map(Node::name), Some(None));
    assert!(!song.nodes().contains(RHYTHM));
}

#[test]
fn a_songs_own_settings_are_checked_with_the_rest() {
    let swung = |feel| refused([song::Edit::Feel(Some(feel)).into()]);
    assert_eq!(swung(0.2), None);
    assert!(matches!(
        swung(0.9),
        Some(Refused::Song(song::Refused {
            param: ConductorParam::Feel,
            ..
        }))
    ));
    let timing = |change: fn(&mut crate::timing::LiveTiming)| {
        let mut timing = song().song().timing;
        change(&mut timing);
        refused([song::Edit::Timing(timing).into()])
    };
    assert_eq!(
        timing(|timing| timing.launch = Boundary::Bars { count: 4 }),
        None
    );
    assert_eq!(
        timing(|timing| timing.launch = Boundary::Bars { count: 0 }),
        Some(Refused::LaunchBars(0))
    );
    assert_eq!(
        timing(|timing| timing.launch = Boundary::Bars { count: 64 }),
        None
    );
    assert_eq!(
        timing(|timing| timing.launch = Boundary::Bars { count: 65 }),
        Some(Refused::LaunchBars(65))
    );
    assert_eq!(
        timing(|timing| timing.launch = Boundary::Cycle { node: NOTES }),
        None
    );
    assert_eq!(
        timing(|timing| timing.launch = Boundary::Cycle {
            node: id!(NodeId(9))
        }),
        Some(Refused::NoNode(id!(NodeId(9))))
    );
    assert_eq!(
        timing(|timing| timing.late_tolerance_steps = 5),
        Some(Refused::LateTolerance(5))
    );

    // A project made of parts is asked what a change is.
    let by_hand = Song {
        feel: Some(0.9),
        ..song().song().clone()
    };
    let made = Project::new(
        by_hand,
        Nodes::default(),
        Mixer::default(),
        Arrangement::default(),
        Modulations::default(),
        Macros::default(),
    );
    assert!(matches!(made, Err(Refused::Song(_))));
}

#[test]
fn what_holds_at_a_place_is_the_instances_settings_over_the_songs() {
    let second = id!(InstanceId(2));
    let a_minor = Key::new(MidiNote::nearest(57), Scale::MINOR);
    let slower = arrangement::Edit::Set {
        param: crate::arrangement::param::ContextParam::Conductor {
            at: IN_VERSE,
            param: ConductorParam::Tempo,
        },
        value: Some(90.0),
    };
    let own = Play::in_section(NOTES);
    let tail = Item::new(ItemId::new(2).unwrap(), BASS, 60, 16, What::Play(own)).unwrap();
    let named = Play {
        context: crate::arrangement::item::ContextMode::Instance(second),
        ..Play::of(NOTES)
    };
    let named = Item::new(ItemId::new(3).unwrap(), BASS, 96, 16, What::Play(named)).unwrap();
    let edits = [
        arrangement::Edit::AddInstance(Instance::new(second, VERSE, 128)).into(),
        song::Edit::Harmony(Some(DEGREES)).into(),
        song::Edit::Feel(Some(0.2)).into(),
        in_verse(Setting::Key(Some(a_minor))),
        in_verse(stand_in(NOTES, OTHER_NOTES)),
        slower.into(),
        arrangement::Edit::Setting {
            at: SettingsRef::Instance(second),
            setting: Setting::Harmony(Some(DEGREES)),
        }
        .into(),
        write(SheetRef::Section(VERSE), tail),
        write(SheetRef::Song, named),
    ];
    let song = song().edited(edits).unwrap();
    let parts = song.parts();
    let whose = |scope: crate::scope::Scope| scope.within().map(|placed| placed.instance.id);

    // In the first instance the verse's settings hold, and the song's where it sets none.
    let first = parts.scope_at(10);
    assert_eq!(whose(first), Some(FIRST));
    assert_eq!(first.key(), &a_minor);
    assert_eq!(first.tempo().as_f32(), 90.0);
    assert_eq!(first.feel(), Some(0.2));
    assert_eq!(first.harmony(), Some((DEGREES, 0)));
    assert_eq!(first.stand_in(NOTES), Some(OTHER_NOTES));
    assert_eq!(first.time_signature(), song.song().time_signature);
    assert_eq!(parts.scope_in(FIRST), Some(first));
    // A harmony an instance sets is read from the instance's first step.
    assert_eq!(parts.scope_at(130).harmony(), Some((DEGREES, 128)));
    // Between instances only the song's hold.
    let between = parts.scope_at(100);
    assert_eq!(between, parts.song_scope());
    assert_eq!(whose(between), None);
    assert_eq!(between.key(), &song.song().key);
    assert_eq!(between.tempo().as_f32(), 128.0);
    assert_eq!(between.harmony(), Some((DEGREES, 0)));
    assert_eq!(between.stand_in(NOTES), None);
    assert!(parts.scope_in(id!(InstanceId(9))).is_none());

    // The verse's item runs twelve steps past the verse and lies over the song's item
    // there; where it sounds past the verse, it is still played in its instance.
    let lay = song.parts().lay();
    let shown: Vec<_> = lay.lane(BASS).iter().collect();
    let stretches = shown.iter().map(|shown| {
        let within = shown.laid.within().map(|placed| placed.instance.id);
        (
            shown.from,
            shown.until,
            shown.laid.item().id().get(),
            within,
        )
    });
    assert_eq!(
        stretches.collect::<Vec<_>>(),
        [
            (60, 76, 2, Some(FIRST)),
            (76, 80, 1, None),
            (96, 112, 3, None),
            (188, 204, 2, Some(second))
        ]
    );
    assert_eq!(whose(parts.scope_at(70)), None);
    assert_eq!(whose(parts.scope_of(&shown[0].laid, 70)), Some(FIRST));
    assert_eq!(whose(parts.scope_of(&shown[3].laid, 200)), Some(second));
    // The song's item is played in whatever each note sounds in, and one that names
    // an instance is played in that one wherever it lies.
    assert_eq!(whose(parts.scope_of(&shown[1].laid, 78)), None);
    assert_eq!(whose(parts.scope_of(&shown[2].laid, 100)), Some(second));
}

/// The song with two share curves, the first shifted, and the share `read` reversed.
fn with_a_reversed_share(read: NodeId) -> Project {
    let share = || curve(ValueUnit::Normalized, ValueMode::Ramp, 16, 0.5);
    let edits = [
        add(named(SHARE, name!("Share"), share())),
        add(named(OTHER_SHARE, name!("Other share"), share())),
        add(named(
            SHIFTED,
            name!("Shifted"),
            apply(Transform::Shift { steps: 0 }, SHARE),
        )),
        add(named(
            REVERSED,
            name!("Reversed"),
            apply(Transform::Reverse, read),
        )),
    ];
    song().edited(edits).unwrap()
}

const SHIFTED: NodeId = id!(NodeId(5));
const SHARE: NodeId = id!(NodeId(6));
const REVERSED: NodeId = id!(NodeId(7));
const OTHER_SHARE: NodeId = id!(NodeId(8));
const SHIFTING: Address = Address::Node {
    node: SHIFTED,
    param: crate::material::transform::NodeParam::ShiftSteps,
};

fn moving_by(target: Address, node: NodeId) -> Edit {
    let held = Modulation {
        id: id!(ModulationId(1)),
        name: name!("Move"),
        target: target.into(),
        node,
    };
    modulation::Edit::Add(held).into()
}

#[test]
fn a_modulation_does_not_move_a_node_its_curve_reads() {
    let feedback = |at| Refused::Feedback {
        modulation: id!(ModulationId(1)),
        at,
    };
    // The curve reads the shifted share, whose shift it would move. A draft may come
    // round so as it is changed; finishing it is refused.
    let reading = with_a_reversed_share(SHIFTED);
    let mut draft = reading.draft();
    assert_eq!(draft.apply(moving_by(SHIFTING, REVERSED)), Ok(()));
    assert_eq!(draft.finish(), Err(feedback(None)));

    // So it does through a macro that turns the shift, whichever is made first.
    let slot = MacroSlot::ALL[0];
    let turning = macros::Edit::Add {
        slot,
        held: macros::Macro::new(name!("Shift")),
    };
    let binding = macros::Binding::new(SHIFTING.into(), 0.0, 1.0).unwrap();
    let bound = macros::Edit::Bind { slot, binding };
    let by_macro = moving_by(Address::Macro(slot), REVERSED);
    let turned = [
        turning.clone().into(),
        by_macro.clone(),
        bound.clone().into(),
    ];
    assert_eq!(reading.edited(turned), Err(feedback(None)));
    let turned = [turning.into(), bound.into(), by_macro];
    assert_eq!(reading.edited(turned), Err(feedback(None)));
    // Any edit that makes the curve read what it moves is refused when the draft is
    // finished, an edit of the nodes among them.
    let other = with_a_reversed_share(OTHER_SHARE);
    let moved = other.edited([moving_by(SHIFTING, REVERSED)]).unwrap();
    let rewired = node::Edit::Redefine(apply(Transform::Reverse, SHIFTED));
    let rewired = nodes::Edit::Node {
        node: REVERSED,
        edit: rewired,
    };
    assert_eq!(moved.edited([rewired.into()]), Err(feedback(None)));

    // A curve that reads another share moves the shifted one, until a section or an
    // instance stands the shifted share in for the other, which a project made whole
    // refuses.
    let standing = moved.edited([in_verse(stand_in(OTHER_SHARE, SHIFTED))]);
    assert_eq!(standing, Err(feedback(Some(IN_VERSE))));
    let standing = moved.edited([in_first(stand_in(OTHER_SHARE, SHIFTED))]);
    assert_eq!(standing, Err(feedback(Some(IN_FIRST))));
    let parts = moved.parts();
    let mut arrangement = moved.arrangement().draft();
    let stood_in = arrangement::Edit::Setting {
        at: IN_VERSE,
        setting: stand_in(OTHER_SHARE, SHIFTED),
    };
    arrangement.apply(stood_in).unwrap();
    let whole = Project::new(
        parts.song.clone(),
        moved.nodes().clone(),
        parts.mixer.clone(),
        arrangement.finish().unwrap(),
        parts.modulations.clone(),
        parts.macros.clone(),
    );
    assert_eq!(whole, Err(feedback(Some(IN_VERSE))));
}

#[test]
fn lifting_what_is_not_held_is_refused_as_unbinding_what_is_not_bound_is() {
    let tempo = Address::Song(ConductorParam::Tempo);
    let lift = in_verse(Setting::Pin {
        address: tempo,
        value: None,
    });
    let not_pinned = arrangement::Refused::NotPinned {
        at: IN_VERSE,
        address: tempo,
    };
    assert_eq!(
        refused([lift.clone()]),
        Some(Refused::Arrangement(not_pinned))
    );
    let held = in_verse(Setting::Pin {
        address: tempo,
        value: Some(100.0),
    });
    assert_eq!(refused([held, lift]), None);

    let read_as_itself = in_first(Setting::StandIn {
        node: NOTES,
        stand_in: None,
    });
    let not_stood_in = arrangement::Refused::NotStoodIn {
        at: IN_FIRST,
        node: NOTES,
    };
    let refusal = Some(Refused::Arrangement(not_stood_in));
    assert_eq!(refused([read_as_itself.clone()]), refusal);
    assert_eq!(
        refused([in_first(stand_in(NOTES, OTHER_NOTES)), read_as_itself]),
        None
    );
    // A node stands in for no node but another, whether or not one stands in for it:
    // having it read as itself is the edit that lifts its stand-in.
    let for_itself = arrangement::Refused::StandInForItself {
        at: IN_FIRST,
        node: NOTES,
    };
    let for_itself = Some(Refused::Arrangement(for_itself));
    assert_eq!(refused([in_first(stand_in(NOTES, NOTES))]), for_itself);
    let stood_in = in_first(stand_in(NOTES, OTHER_NOTES));
    assert_eq!(
        refused([stood_in, in_first(stand_in(NOTES, NOTES))]),
        for_itself
    );
    let slot = MacroSlot::ALL[0];
    let unbind = macros::Edit::Unbind {
        slot,
        target: tempo.into(),
    };
    assert!(matches!(refused([unbind.into()]), Some(Refused::Macros(_))));
}
