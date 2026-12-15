//! Small songs for the tests of this crate: nodes given by number, and nothing else
//! unless a test adds it.

use crate::played::Played;
use crate::walk::Walk;
use cadence_id::{id, InstanceId, ItemId, LaneId, NodeId, RackId, SectionId};
use cadence_model::arrangement::item::{Item, Play, What};
use cadence_model::arrangement::lane::Lane;
use cadence_model::arrangement::section::{Instance, Section, SectionName, Setting, SettingsRef};
use cadence_model::arrangement::{self, Arrangement, SheetRef};
use cadence_model::material::kind::ValueUnit;
use cadence_model::material::node::{Body, Node, NodeName};
use cadence_model::material::nodes;
use cadence_model::material::transform::Transform;
use cadence_model::project::{Draft, Edit, Parts, Project};
use cadence_model::song;
use cadence_music::curve::{Point, ValueMode};
use cadence_music::key::Key;
use cadence_music::note::{Note, NoteGate, Offset, Tone, Velocity};
use cadence_music::pitch::Pitch;
use cadence_music::scale::Scale;
use cadence_notation::name;
use cadence_notation::note::MidiNote;
use cadence_sound::instrument::Instrument;
use cadence_sound::mixer::{self, Rack};

/// The one rack of a band, and the one lane that plays it.
pub const RACK: RackId = id!(RackId(1));
pub const LANE: LaneId = id!(LaneId(1));

pub fn n(number: u64) -> NodeId {
    NodeId::new(number).expect("a node of a test is numbered from one")
}

/// The edit that adds a node under a number.
pub fn node(number: u64, body: Body) -> Edit {
    let name = NodeName::new(&format!("node {number}")).expect("a short name");
    let node = Node::new(n(number), Some(name), body).expect("a well-formed node");
    nodes::Edit::Add(node).into()
}

/// A song in C major from middle C with these nodes, added in the order given: its
/// first degree is note 60, its second 62 and its third 64.
pub fn song(nodes: impl IntoIterator<Item = (u64, Body)>) -> Project {
    let key = Key::new(MidiNote::nearest(60), Scale::MAJOR);
    let key = std::iter::once(Edit::Song(song::Edit::Key(key)));
    let edits = nodes.into_iter().map(|(number, body)| node(number, body));
    let made = Project::titled(name!("Test")).edited(key.chain(edits));
    made.expect("the nodes of a test hold together")
}

/// A degree at the start of its step, three quarters of a step long.
pub fn degree(number: i16) -> Note {
    Note::degree(number)
}

/// The same note elsewhere in its step.
pub fn at(note: Note, offset: f32) -> Note {
    Note {
        offset: Offset::new(offset).expect("an offset within a step"),
        ..note
    }
}

/// A fixed note at the start of its step.
pub fn fixed(number: u8) -> Note {
    Note::of(Pitch::Midi(MidiNote::new(number).expect("a note")))
}

/// A degree held for so many steps.
pub fn held_for(number: i16, steps: f32) -> Note {
    Note::new(Tone {
        pitch: Pitch::degree(number),
        velocity: Velocity::DEFAULT,
        gate: NoteGate::new(steps).expect("a gate"),
    })
}

pub fn notes(length: u32, written: &[(u32, Note)]) -> Body {
    Body::Notes {
        length_steps: length,
        written: written.iter().copied().collect(),
    }
}

/// A rhythm drawn out: `x` for a hit and anything else for none.
pub fn rhythm(drawn: &str) -> Body {
    Body::Rhythm {
        steps: drawn.chars().map(|step| step == 'x').collect(),
    }
}

pub fn curve(unit: ValueUnit, mode: ValueMode, period: u32, points: &[(u32, f32)]) -> Body {
    let points = points.iter().map(|&(step, value)| Point { step, value });
    Body::Values {
        unit,
        period,
        mode,
        points: points.collect(),
    }
}

pub fn stage(transform: Transform, main: u64, sides: &[u64]) -> Body {
    Body::Apply {
        transform,
        bypassed: false,
        main: n(main),
        sides: sides.iter().map(|&side| n(side)).collect(),
    }
}

/// A song of these nodes with one lane, on a rack that plays notes.
pub fn band(nodes: impl IntoIterator<Item = (u64, Body)>) -> Project {
    band_on(Instrument::demo_lead(), nodes)
}

/// A song of these nodes with one lane, on a rack that plays notes on `instrument`.
pub fn band_on(instrument: Instrument, nodes: impl IntoIterator<Item = (u64, Body)>) -> Project {
    let rack = Rack::playing(RACK, name!("Lead"), instrument);
    let lane = Lane::new(LANE, name!("Lead"), RACK);
    let edits = [
        mixer::Edit::AddRack(rack).into(),
        arrangement::Edit::AddLane(lane).into(),
    ];
    let made = song(nodes).edited(edits);
    made.expect("a lane on a rack")
}

pub fn item_id(number: u64) -> ItemId {
    ItemId::new(number).expect("an item of a test is numbered from one")
}

/// The edit that writes an item on the band's lane, from a step of the song.
pub fn item(number: u64, play: Play, start: u32, length: u32) -> Edit {
    let item = Item::new(
        item_id(number),
        LANE,
        start as i32,
        length,
        What::Play(play),
    );
    let item = item.expect("an item within the song");
    let at = SheetRef::Song;
    arrangement::Edit::AddItem { at, item }.into()
}

/// What a lane sounds at a step of the song.
pub fn heard_on(walk: &mut Walk<'_>, lane: LaneId, song_step: u32) -> Vec<Played> {
    let parts = walk.parts;
    let held = parts.arrangement.lane(lane).expect("the lane is there");
    let lay = parts.lay();
    let shown = lay.at(lane, song_step.into());
    shown.map_or_else(Vec::new, |shown| {
        let played = walk.played(held, shown, song_step);
        played.expect("the lane reads")
    })
}

/// What the band's lane sounds at a step of the song.
pub fn heard(walk: &mut Walk<'_>, song_step: u32) -> Vec<Played> {
    heard_on(walk, LANE, song_step)
}

/// The key a scale makes on a root, given as the number of its note.
pub fn key(root: u8, scale: Scale) -> Key {
    Key::new(MidiNote::nearest(i32::from(root)), scale)
}

/// A curve of degrees that holds each point until the next: what a harmony is.
pub fn degrees(period: u32, points: &[(u32, f32)]) -> Body {
    curve(ValueUnit::Degrees, ValueMode::Hold, period, points)
}

pub fn section_id(number: u64) -> SectionId {
    SectionId::new(number).expect("a section of a test is numbered from one")
}

pub fn instance_id(number: u64) -> InstanceId {
    InstanceId::new(number).expect("an instance of a test is numbered from one")
}

/// The edit that adds a section of so many steps, which sets nothing and plays nothing.
pub fn section(number: u64, length: u32) -> Edit {
    let name = SectionName::new(&format!("section {number}")).expect("a short name");
    arrangement::Edit::AddSection(Section::new(section_id(number), name, length)).into()
}

/// The edit that places a section from a step of the song.
pub fn instance(number: u64, section: u64, start: u32) -> Edit {
    let instance = Instance::new(instance_id(number), section_id(section), start);
    arrangement::Edit::AddInstance(instance).into()
}

/// The edit that has a section set something for every instance of it.
pub fn in_section(number: u64, setting: Setting) -> Edit {
    let at = SettingsRef::Section(section_id(number));
    arrangement::Edit::Setting { at, setting }.into()
}

/// The edit that has one instance set something over what its section sets.
pub fn in_instance(number: u64, setting: Setting) -> Edit {
    let at = SettingsRef::Instance(instance_id(number));
    arrangement::Edit::Setting { at, setting }.into()
}

/// The edit that writes an item for the band's lane on a section's sheet, from a step
/// counted from the section's first: one before it is a pickup.
pub fn section_item(section: u64, number: u64, play: Play, start: i32, length: u32) -> Edit {
    let item = Item::new(item_id(number), LANE, start, length, What::Play(play));
    let item = item.expect("an item a song could hold");
    let at = SheetRef::Section(section_id(section));
    arrangement::Edit::AddItem { at, item }.into()
}

/// A draft whose arrangement is whole, so a walk can read parts that would not finish as
/// a project (a cyclic graph, a chain past `MAX_DEPTH`, or a modulation that reads what
/// it moves).
pub struct Unfinished {
    draft: Draft,
    arrangement: Arrangement,
}

impl Unfinished {
    pub fn parts(&self) -> Parts<'_> {
        let parts = self.draft.parts();
        Parts {
            song: parts.song,
            nodes: parts.nodes,
            mixer: parts.mixer,
            arrangement: &self.arrangement,
            modulations: parts.modulations,
            macros: parts.macros,
        }
    }
}

/// Applies `edits` to a draft of `project` without finishing it as a project, keeping
/// its arrangement whole so a walk can read its parts.
pub fn unfinished(project: &Project, edits: impl IntoIterator<Item = Edit>) -> Unfinished {
    let mut draft = project.draft();
    for edit in edits {
        draft.apply(edit).expect("each edit applies to the draft");
    }
    let arrangement = draft
        .parts()
        .arrangement
        .clone()
        .finish()
        .expect("the arrangement of a test is whole");
    Unfinished { draft, arrangement }
}
