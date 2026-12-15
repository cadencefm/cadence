//! Sounds, scores and notes for the tests of the voices and of the step clock, all
//! built in memory.

use super::{Block, Now, Played, Pool};
use crate::modular_voice::fixture::{adjust, default_synth_zone};
use cadence_dsp::tempo::Bpm;
use cadence_id::{id, RackId, ZoneId};
use cadence_music::note::{NoteGate, Offset, Tone, Tones, Velocity};
use cadence_music::time::EndRule;
use cadence_notation::note::MidiNote;
use cadence_playback::samples::SampleBank;
use cadence_playback::score::{Builder, Lock, Score, Sounded, Span, Start, Tempo};
use cadence_playback::sound::{Slot, Sound};
use cadence_sound::control::InstrumentParam;
use cadence_sound::instrument::{ChokeGroup, Instrument, KeyRange, ModuleKind, RackParam, Zone};
use cadence_sound::mixer::{LiveFlags, Mixer, MixerName, Rack, Strip, MAX_RACKS};
use std::sync::Arc;

pub(crate) const RATE: f64 = 48_000.0;
pub(crate) const BPM: Bpm = Bpm::DEFAULT;

/// A synth of one zone.
pub(crate) const LEAD: RackId = id!(RackId(1));
/// A rack with no instrument.
pub(crate) const ROOM: RackId = id!(RackId(2));
/// A kit: a shut hat and an open hat that choke each other, and a kick.
pub(crate) const KIT: RackId = id!(RackId(3));
pub(crate) const HAT_SHUT: u8 = 42;
pub(crate) const HAT_OPEN: u8 = 46;
pub(crate) const KICK: u8 = 36;

pub(crate) const FIRST: ZoneId = ZoneId::FIRST;

pub(crate) fn key(number: u8) -> MidiNote {
    MidiNote::new(number).expect("a key")
}

/// A synth zone whose note speaks within a millisecond and is gone `release_ms` after
/// it is let go.
pub(crate) fn zone_gone_after(release_ms: f32) -> Zone {
    let mut zone = default_synth_zone();
    adjust(&mut zone, 4, |kind| {
        if let ModuleKind::Env(amp) = kind {
            amp.attack_ms = 1.0;
            amp.decay_ms = 50.0;
            amp.sustain = 0.8;
            amp.release_ms = release_ms;
        }
    });
    zone
}

/// A synth zone gone 20 ms after its note is let go.
pub(crate) fn short_zone() -> Zone {
    zone_gone_after(20.0)
}

/// A zone that answers to one key alone.
pub(crate) fn on_key(mut zone: Zone, key: u8, group: Option<u8>) -> Zone {
    zone.set_keys(KeyRange::only(key).expect("a key"));
    zone.set_choke_group(group.map(|number| ChokeGroup::new(number).expect("a group")));
    zone
}

pub(crate) fn zones(zones: impl IntoIterator<Item = Zone>) -> Instrument {
    let numbered = zones.into_iter().zip(1u16..);
    let zones = numbered.map(|(zone, number)| (ZoneId::new(number).expect("from one"), zone));
    Instrument::new(None, zones.collect()).expect("zones an instrument takes")
}

/// A shut hat (zone 1) and an open hat that rings for two seconds (zone 2), which
/// choke each other, and a kick (zone 3).
pub(crate) fn kit() -> Instrument {
    zones([
        on_key(short_zone(), HAT_SHUT, Some(1)),
        on_key(zone_gone_after(2_000.0), HAT_OPEN, Some(1)),
        on_key(short_zone(), KICK, None),
    ])
}

pub(crate) fn rack(id: RackId, name: &str, instrument: Instrument) -> Rack {
    Rack::playing(id, MixerName::new(name).expect("a short name"), instrument)
}

/// The lead with this instrument, the room, and the kit.
pub(crate) fn racks_with(lead: Instrument) -> Vec<Rack> {
    vec![
        rack(LEAD, "Lead", lead),
        Rack::empty(ROOM, MixerName::new("Room").expect("a short name")),
        rack(KIT, "Kit", kit()),
    ]
}

pub(crate) fn racks() -> Vec<Rack> {
    racks_with(Instrument::of(short_zone()))
}

pub(crate) fn sound(racks: Vec<Rack>, steps: usize) -> Sound {
    sound_under(racks, LiveFlags::default(), steps)
}

/// Racks as they are heard while muted and soloed as `flags` say.
pub(crate) fn sound_under(racks: Vec<Rack>, flags: LiveFlags, steps: usize) -> Sound {
    let mixer = Mixer::new(Strip::master(), racks, Vec::new()).expect("racks a mixer takes");
    Sound::new(mixer, flags, Arc::from([]), steps, Err).expect("nothing followed")
}

pub(crate) fn tone(note: u8) -> Tone<MidiNote> {
    Tone {
        pitch: key(note),
        velocity: Velocity::DEFAULT,
        gate: NoteGate::DEFAULT,
    }
}

pub(crate) fn tones(notes: &[u8]) -> Sounded {
    let tones: Vec<_> = notes.iter().map(|&note| tone(note)).collect();
    Tones::new(&tones).expect("tones a note sounds together")
}

/// A lock on one of the instrument's own parameters, at a value.
pub(crate) fn lock(param: RackParam, value: f32) -> Lock {
    let position = param.spec().normalize(value);
    Lock::new(InstrumentParam::Rack { param }.into(), position)
}

/// A song of so many steps over a sound, that loops.
pub(crate) fn song(sound: Sound) -> Builder {
    let span = Span::Song { end: EndRule::Loop };
    let tempo = Tempo::steady(BPM);
    let steps = sound.steps();
    Builder::new(span, steps, tempo, sound, []).expect("a sound that fits its score")
}

/// A looping song of four steps over the lead, the room and the kit, with nothing
/// written in it.
pub(crate) fn empty_song() -> Score {
    song(sound(racks(), 4)).finish().expect("a score")
}

/// How many frames a step lasts at the tempo and the rate of the tests.
pub(crate) fn step_frames() -> f64 {
    BPM.step_seconds() * RATE
}

/// The frame sound is first heard on.
pub(crate) fn first_heard(frames: &[[f32; 2]]) -> Option<usize> {
    let heard = |frame: &[f32; 2]| frame[0].abs().max(frame[1].abs()) > 1e-5;
    frames.iter().position(heard)
}

/// A note written at a slot of a score being made.
pub(crate) fn write(score: &mut Builder, slot: usize, rack: RackId, within: f32, notes: &[u8]) {
    let offset = Offset::new(within).expect("a place within a step");
    let written = score.play(slot, rack, None, Start::on_time(offset), tones(notes), &[]);
    written.expect("a note the score takes");
}

pub(crate) fn slot(score: &Score, rack: RackId) -> Slot {
    score.sound().slot_of(rack).expect("a rack of the sound")
}

/// A score and the samples it plays, as notes are struck against them.
pub(crate) fn now<'a>(score: &'a Score, samples: &'a SampleBank) -> Now<'a> {
    Now {
        score,
        samples,
        bpm: BPM,
        frames: 0,
    }
}

/// A note of the score on a rack, at the start of the transport, with no locks.
pub(crate) fn played<'a>(score: &Score, rack: RackId, tones: &'a Sounded) -> Played<'a> {
    Played {
        rack: slot(score, rack),
        lane: None,
        tones,
        locks: &[],
        seed: 7,
        position: 0.0,
    }
}

/// The loudest each rack's sound, each rack's scope and the preview were over a
/// stretch.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Heard {
    racks: [[f32; 2]; MAX_RACKS],
    scopes: [f32; MAX_RACKS],
    pub(crate) preview: f32,
}

impl Heard {
    pub(crate) fn rack(&self, score: &Score, rack: RackId) -> f32 {
        let [left, right] = self.sides(score, rack);
        left.max(right)
    }

    /// The loudest a rack's sound was on the left and on the right.
    pub(crate) fn sides(&self, score: &Score, rack: RackId) -> [f32; 2] {
        self.racks[slot(score, rack).index()]
    }

    pub(crate) fn scope(&self, score: &Score, rack: RackId) -> f32 {
        self.scopes[slot(score, rack).index()]
    }
}

/// Renders so many frames of the pool's voices with no samples, and says how loud
/// everything was.
pub(crate) fn listen(pool: &mut Pool, score: &Score, frames: usize) -> Heard {
    let mut heard = Heard::silence();
    render(pool, score, &SampleBank::default(), frames, |block| {
        heard.hear(score, block);
    });
    heard
}

/// Renders so many frames of the pool's voices playing these samples, and gives
/// the left side of one rack's sound.
pub(crate) fn record(
    pool: &mut Pool,
    score: &Score,
    bank: &SampleBank,
    frames: usize,
    rack: RackId,
) -> Vec<f64> {
    let both = record_both(pool, score, bank, frames, rack);
    both.iter().map(|[left, _]| *left).collect()
}

/// What a rack's voices play on each side over so many frames.
pub(crate) fn record_both(
    pool: &mut Pool,
    score: &Score,
    bank: &SampleBank,
    frames: usize,
    rack: RackId,
) -> Vec<[f64; 2]> {
    let mut recorded = Vec::with_capacity(frames);
    let slot = slot(score, rack);
    render(pool, score, bank, frames, |block| {
        let sound = block.sound(slot).unwrap_or(&[]);
        recorded.extend(sound.iter().map(|frame| frame.map(f64::from)));
    });
    recorded
}

fn render(
    pool: &mut Pool,
    score: &Score,
    bank: &SampleBank,
    frames: usize,
    mut rendered: impl FnMut(&Block),
) {
    let mut block = Block::new();
    let mut left = frames;
    while left > 0 {
        let now = left.min(64);
        left -= now;
        pool.render(score.sound(), bank, now, &mut block, None);
        rendered(&block);
    }
}

impl Heard {
    fn silence() -> Self {
        Self {
            racks: [[0.0; 2]; MAX_RACKS],
            scopes: [0.0; MAX_RACKS],
            preview: 0.0,
        }
    }

    /// Takes in a block the voices rendered.
    pub(crate) fn hear(&mut self, score: &Score, block: &Block) {
        for rack in score.sound().mixer().racks() {
            let slot = slot(score, rack.id());
            let index = slot.index();
            if let Some(sound) = block.sound(slot) {
                for frame in sound {
                    for (peak, side) in self.racks[index].iter_mut().zip(frame) {
                        *peak = peak.max(side.abs());
                    }
                }
            }
            if let Some(scope) = block.scope(slot) {
                let peak = scope.iter().map(|sample| sample.abs()).fold(0.0, f32::max);
                self.scopes[index] = self.scopes[index].max(peak);
            }
        }
        if let Some(preview) = block.previewed() {
            let peak = preview.iter().map(|f| f[0].abs().max(f[1].abs()));
            self.preview = self.preview.max(peak.fold(0.0, f32::max));
        }
    }
}

/// How long a note hit by hand or tried out is held, in seconds.
pub(crate) const HELD: f64 = 0.22;

/// How many frames so many milliseconds last.
pub(crate) fn ms(milliseconds: f64) -> usize {
    (milliseconds * 0.001 * RATE) as usize
}
