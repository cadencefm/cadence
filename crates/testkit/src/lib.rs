//! What tests across the workspace share: synthetic audio, small songs to start from,
//! and, in [`shapes`], songs of a shape made at a size.
//!
//! A dev-dependency only. Nothing here is compiled into the editor, and nothing here
//! reads a file that is not made by the test using it. A crate this one depends on
//! keeps its own fixtures, since it cannot depend on this one.

use cadence_dsp::sampler_voice::SampleFrames;
use cadence_id::{id, RackId, ZoneId};
use cadence_model::arrangement::item::{Item, Play, What};
use cadence_model::arrangement::lane::Lane;
use cadence_model::arrangement::{self, SheetRef};
use cadence_model::material::node::{Body, Node};
use cadence_model::material::nodes;
use cadence_model::project::{Edit, Project};
use cadence_model::song;
use cadence_music::note::{Note, NoteGate, Tone};
use cadence_music::tempo::BarCount;
use cadence_notation::name;
use cadence_sound::instrument::{Graph, Instrument, ModuleKind, Zone};
use cadence_sound::mixer::{self, Rack};

pub mod shapes;

/// The rack [`bar_of`] plays.
pub const RACK: RackId = id!(RackId(1));

/// A steady level for so many frames at 48 kHz, in one channel.
pub fn level(frames: usize) -> SampleFrames {
    let audio = SampleFrames::new(48_000, vec![0.25; frames].into_boxed_slice(), None);
    audio.expect("a level is of at least one frame")
}

/// A sine at 440 Hz and a quarter of full scale for so many frames at 48 kHz, in one
/// channel: something a sampler can be heard playing, where a steady level is taken
/// out by whatever blocks what does not move.
pub fn tone(frames: usize) -> SampleFrames {
    let turn = std::f32::consts::TAU * 440.0 / 48_000.0;
    let sine = (0..frames).map(|frame| 0.25 * (turn * frame as f32).sin());
    let audio = SampleFrames::new(48_000, sine.collect(), None);
    audio.expect("a tone is of at least one frame")
}

/// A sampled instrument of one zone for each file, numbered from one, whose sampler
/// names the file. Every zone answers to every key.
pub fn sampled(files: &[&str]) -> Instrument {
    let zone = |file: &str| {
        let player = Graph::sample_player();
        let mut modules = player.modules().to_vec();
        for module in &mut modules {
            if let ModuleKind::Sampler(sampler) = &mut module.kind {
                sampler.path = Some(file.to_owned());
            }
        }
        let graph = Graph::new(modules, player.cables().to_vec());
        Zone::new(
            name!("Hit"),
            graph.expect("a sample player with a file named"),
        )
    };
    let zones = files.iter().zip(1..).map(|(file, number)| {
        let id = ZoneId::new(number).expect("zones are numbered from one");
        (id, zone(file))
    });
    Instrument::new(None, zones.collect()).expect("an instrument of at least one file")
}

/// A song of one bar of four beats at 128 BPM, in which one lane holds a note of
/// `instrument`, on rack [`RACK`], for each beat: something is sounding from the
/// first frame of the bar to the last.
pub fn bar_of(instrument: Instrument) -> Project {
    let (lane, beats) = (id!(LaneId(1)), id!(NodeId(1)));
    let held = Tone {
        gate: NoteGate::clamped(4.0),
        ..Tone::default()
    };
    let written = (0..16).step_by(4).map(|step| (step, Note::new(held)));
    let body = Body::Notes {
        length_steps: 16,
        written: written.collect(),
    };
    let node = Node::new(beats, Some(name!("Beats")), body).expect("four notes in a bar");
    let item = Item::new(id!(ItemId(1)), lane, 0, 16, What::Play(Play::of(beats)));
    let edits: [Edit; 6] = [
        song::Edit::Bars(BarCount::new(1).expect("one bar")).into(),
        song::Edit::Tempo(128.0).into(),
        nodes::Edit::Add(node).into(),
        mixer::Edit::AddRack(Rack::playing(RACK, name!("Played"), instrument)).into(),
        arrangement::Edit::AddLane(Lane::new(lane, name!("Lane"), RACK)).into(),
        arrangement::Edit::AddItem {
            at: SheetRef::Song,
            item: item.expect("an item inside the bar"),
        }
        .into(),
    ];
    let song = Project::titled(name!("One bar")).edited(edits);
    song.expect("one bar of one lane is a song")
}
