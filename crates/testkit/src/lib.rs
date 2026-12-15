//! What tests across the workspace share: synthetic audio, small songs to start
//! from, and a real-time heap probe ([`heap_probe`]).
//!
//! A dev-dependency only. Nothing here is compiled into the editor, and nothing here
//! reads a file that is not made by the test using it. A crate this one depends on
//! keeps its own fixtures, since it cannot depend on this one.

pub mod heap_probe;

/// Installs [`heap_probe::HeapProbe`] as this test binary's global allocator so
/// [`heap_probe::assert_no_heap_operations`] observes every allocation, reallocation and
/// free on the calling thread.
///
/// Invoke once at crate root under `#[cfg(test)]` in each crate whose tests verify
/// zero-heap real-time paths.
#[macro_export]
macro_rules! install_heap_probe {
    () => {
        const _: () = {
            #[global_allocator]
            static ALLOCATOR: $crate::heap_probe::HeapProbe = $crate::heap_probe::HeapProbe;
        };
    };
}

use cadence_dsp::sampler_voice::SampleFrames;
use cadence_id::{id, ItemId, LaneId, NodeId, RackId, ZoneId};
use cadence_model::arrangement::item::{Item, Play, What};
use cadence_model::arrangement::lane::Lane;
use cadence_model::arrangement::section::{Instance, Section};
use cadence_model::arrangement::{self, SheetRef};
use cadence_model::groove_bank::GrooveBankRef;
use cadence_model::material::node::{Body, Node};
use cadence_model::material::nodes;
use cadence_model::project::{Edit, Project};
use cadence_model::song;
use cadence_model::store::{SongStore, StoreError};
use cadence_music::note::{Note, NoteGate, Tone};
use cadence_music::tempo::BarCount;
use cadence_notation::name;
use cadence_sound::filter_grooves::GrooveBank;
use cadence_sound::instrument::{Graph, Instrument, ModuleKind, Zone};
use cadence_sound::mixer::{self, Rack};
use cadence_sound::sample::{SampleData, Undecoded};
use std::path::Path;
use std::sync::Arc;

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

/// Independent exact rational quantization of `level` to signed 16-bit PCM
/// (`sanitize_clamp(level, -1, 1, 0) * 32_767`, rounded half away from zero).
fn exact_pcm_i16(level: f32) -> i16 {
    if level.is_nan() {
        return 0;
    }
    const FULL: i128 = 32_767;
    if level >= 1.0 {
        return FULL as i16;
    }
    if level <= -1.0 {
        return -FULL as i16;
    }
    let raw = level.to_bits();
    let neg = (raw >> 31) != 0;
    let exp = (raw >> 23) & 0xFF;
    let frac = raw & 0x7F_FFFF;
    if exp == 0 && frac == 0 {
        return 0;
    }
    let (mant, shift): (u128, u32) = if exp == 0 {
        (u128::from(frac), 149)
    } else {
        (u128::from((1_u32 << 23) | frac), 150 - exp)
    };
    if shift >= 127 {
        return 0;
    }
    let num = mant * (FULL as u128);
    let half = 1_u128 << (shift - 1);
    let mag = ((num + half) >> shift) as i16;
    if neg {
        -mag
    } else {
        mag
    }
}

/// Exhaustive 16-bit PCM quantization table shared by WAV encoding and device output
/// tests: every one of the 65,534 rounding boundaries between `-32_767` and `32_767`
/// bracketed on both sides (`next_down`, boundary, `next_up`), plus non-finite, out of
/// range, half-way, zero, and subnormal levels, paired with their exact `i16` values.
pub fn pcm_i16_levels() -> Vec<(f32, i16)> {
    const FULL: i32 = 32_767;
    let specials = [
        0.0_f32,
        -0.0,
        1.0,
        -1.0,
        1.0_f32.next_down(),
        (-1.0_f32).next_up(),
        1.0_f32.next_up(),
        (-1.0_f32).next_down(),
        0.5,
        -0.5,
        0.5_f32.next_down(),
        0.5_f32.next_up(),
        (-0.5_f32).next_down(),
        (-0.5_f32).next_up(),
        1.525_925_5e-5,
        -1.525_925_5e-5,
        f32::MIN_POSITIVE,
        -f32::MIN_POSITIVE,
        f32::from_bits(1),
        -f32::from_bits(1),
        2.5,
        -3.0,
        f32::MAX,
        -f32::MAX,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
    ];
    let mut table = Vec::with_capacity((2 * FULL as usize) * 3 + specials.len());
    for level in specials {
        table.push((level, exact_pcm_i16(level)));
    }
    for step in -FULL..FULL {
        let boundary = ((2 * step + 1) as f64 / (2.0 * f64::from(FULL))) as f32;
        for level in [boundary.next_down(), boundary, boundary.next_up()] {
            table.push((level, exact_pcm_i16(level)));
        }
    }
    table
}

/// A song of four bars of four beats at 120 BPM in three lanes, each on its own rack:
/// `Drums` plays a one-bar beat in every bar, `Bass` a two-bar line twice, and `Keys`
/// chords from the second bar to the end of the third, where an instance of a one-bar
/// section, `Break`, silences them.
///
/// Its items are numbered in that order: the beats 1 to 4, the lines 5 and 6, the
/// chords 7 and the silence 8.
pub fn arranged() -> Project {
    let held = |gate: f32| Tone {
        gate: NoteGate::clamped(gate),
        ..Tone::default()
    };
    let notes = |length: u32, every: usize, gate: f32| {
        let written = (0..length)
            .step_by(every)
            .map(|step| (step, Note::new(held(gate))));
        Body::Notes {
            length_steps: length,
            written: written.collect(),
        }
    };
    let node = |id: NodeId, name, body| {
        Node::new(id, Some(name), body).expect("notes inside their length")
    };
    let (beat, line, chords) = (id!(NodeId(1)), id!(NodeId(2)), id!(NodeId(3)));
    let lanes = [
        (id!(LaneId(1)), name!("Drums"), id!(RackId(1)), name!("Kit")),
        (id!(LaneId(2)), name!("Bass"), id!(RackId(2)), name!("Sub")),
        (
            id!(LaneId(3)),
            name!("Keys"),
            id!(RackId(3)),
            name!("Rhodes"),
        ),
    ];
    let [drums, bass, keys] = [0, 1, 2].map(|at| lanes[at].0);
    let item = |number: u64, lane: LaneId, start: i32, length: u32, what: What| {
        let id = ItemId::new(number).expect("items are numbered from one");
        let item = Item::new(id, lane, start, length, what);
        let item = item.expect("an item inside the song");
        arrangement::Edit::AddItem {
            at: SheetRef::Song,
            item,
        }
        .into()
    };
    let mut edits: Vec<Edit> = vec![
        song::Edit::Bars(BarCount::new(4).expect("four bars")).into(),
        song::Edit::Tempo(120.0).into(),
        nodes::Edit::Add(node(beat, name!("Beat"), notes(16, 4, 1.0))).into(),
        nodes::Edit::Add(node(line, name!("Line"), notes(32, 8, 6.0))).into(),
        nodes::Edit::Add(node(chords, name!("Chords"), notes(16, 16, 15.0))).into(),
    ];
    for (lane, lane_name, rack, rack_name) in lanes {
        let instrument = sampled(&[&format!("{rack_name}.wav")]);
        edits.push(mixer::Edit::AddRack(Rack::playing(rack, rack_name, instrument)).into());
        edits.push(arrangement::Edit::AddLane(Lane::new(lane, lane_name, rack)).into());
    }
    for (number, bar) in (1..=4).zip(0..) {
        edits.push(item(
            number,
            drums,
            bar * 16,
            16,
            What::Play(Play::of(beat)),
        ));
    }
    edits.push(item(5, bass, 0, 32, What::Play(Play::of(line))));
    edits.push(item(6, bass, 32, 32, What::Play(Play::of(line))));
    edits.push(item(7, keys, 16, 32, What::Play(Play::of(chords))));
    let (section, instance) = (id!(SectionId(1)), id!(InstanceId(1)));
    let break_ = Section::new(section, name!("Break"), 16);
    edits.push(arrangement::Edit::AddSection(break_).into());
    let placed = Instance::new(instance, section, 32);
    edits.push(arrangement::Edit::AddInstance(placed).into());
    let silence = Item::new(id!(ItemId(8)), keys, 0, 16, What::Silence);
    let silence = silence.expect("a silence inside its instance");
    edits.push(
        arrangement::Edit::AddItem {
            at: SheetRef::Instance(instance),
            item: silence,
        }
        .into(),
    );
    let song = Project::titled(name!("Four bars")).edited(edits);
    song.expect("four bars of three lanes is a song")
}

/// Somewhere nothing is kept: every song, groove bank and sample asked for is
/// missing, and nothing can be kept there.
pub struct Nowhere;

impl SongStore for Nowhere {
    fn load(&self, _path: &Path) -> Result<Project, StoreError> {
        Err(StoreError::Missing)
    }

    fn save(&self, _path: &Path, _project: &Project) -> Result<(), StoreError> {
        Err(StoreError::ReadOnly)
    }

    fn groove_bank(
        &self,
        _song: Option<&Path>,
        _named: &GrooveBankRef,
    ) -> Result<GrooveBank, StoreError> {
        Err(StoreError::Missing)
    }

    fn sample(
        &self,
        _song: Option<&Path>,
        _named: &str,
    ) -> Result<Arc<SampleData>, StoreError<Undecoded>> {
        Err(StoreError::Missing)
    }
}
