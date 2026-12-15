//! The pool of voices: which voice a note takes, what it chokes and what it takes
//! over, the keys held by hand, and the voices' sound rack by rack.

use super::block::Block;
use super::given::Given;
use super::keys::KeysDown;
use super::voice::{Following, Moved, Origin, Seat, Strike, Voice};
use crate::modular_voice::{SampleSource, Samples, VoiceStart, Watched};
use cadence_dsp::finite::sanitize_sample;
use cadence_dsp::gain::stereo_mid;
use cadence_dsp::noise::{mix_seed, SECONDARY_WEYL_SALT_32};
use cadence_dsp::rate::AUDIO_SUB_BLOCK_FRAMES;
use cadence_dsp::tempo::Bpm;
use cadence_id::{LaneId, RackId, ZoneId};
use cadence_notation::note::MidiNote;
use cadence_playback::samples::SampleBank;
use cadence_playback::score::{Lock, Score, Sounded};
use cadence_playback::sound::{Slot, Sound};
use cadence_sound::instrument::{Common, Instrument, ModuleKind, VoiceMode, Zone};
use cadence_sound::mixer::MAX_INSTRUMENTS;

/// How many voices sound at once.
pub const VOICES: usize = 256;
/// The most zones of an instrument one note plays.
const MOST_ZONES_A_NOTE_PLAYS: usize = 8;
/// How many voices taken while sounding are faded out at once.
const FADES: usize = 8;
/// How long the last frame of a voice taken while sounding takes to fade out.
const FADE_SECONDS: f64 = 0.002;
const FADE_FRAMES: (u16, u16) = (16, 2048);
/// How many zones played one note at a time have the pitch they last reached
/// remembered, for the next note to glide from.
const MONO_MEMORY: usize = MAX_INSTRUMENTS * 4;

/// How hard something tried out on a rack is played, against how hard it was struck.
const AUDITION_VELOCITY: f32 = 0.85;
/// The same for a key held by hand.
const KEY_VELOCITY: f32 = 0.90;
/// How hard a sample tried out by itself is played.
const PREVIEW_VELOCITY: f32 = 0.82;
/// How long a hit played by hand is held, in seconds.
const HIT_SECONDS: f64 = 0.22;
/// How long a key held by hand is taken to last, should it never come up.
const KEY_SECONDS: f64 = 25.0;

fn fade_frames(sample_rate: f64) -> u16 {
    ((FADE_SECONDS * sample_rate).round() as u16).clamp(FADE_FRAMES.0, FADE_FRAMES.1)
}

/// How long a zone tried out is held, in seconds: long enough for the slowest of the
/// envelopes that decide its length to open, and between half a second and three.
fn audition_seconds(zone: &Zone) -> f64 {
    let graph = zone.graph();
    let opening = |&slot: &u8| {
        let op = graph.compiled().ops().get(usize::from(slot))?;
        match graph.modules().get(usize::from(op.module_index))?.kind {
            ModuleKind::Env(env) => Some(env.delay_ms.max(0.0) + env.attack_ms.max(0.0)),
            _ => None,
        }
    };
    let envelopes = graph.compiled().lifetime_envs().iter();
    let slowest_ms = envelopes.filter_map(opening).fold(4.0_f32, f32::max);
    (f64::from(slowest_ms) * 0.001 + 0.3).clamp(0.5, 3.0)
}

/// What a note is struck against.
#[derive(Clone, Copy)]
pub struct Now<'a> {
    pub score: &'a Score,
    pub samples: &'a SampleBank,
    pub sample_rate: f64,
    pub bpm: Bpm,
    /// How many frames have been rendered since the engine started, which is where
    /// whatever runs free of the notes is in its cycle.
    pub frames: u64,
}

impl Now<'_> {
    fn sound(&self) -> &Sound {
        self.score.sound()
    }

    fn clock_seconds(&self) -> f64 {
        self.frames as f64 / self.sample_rate
    }
}

/// A note of the score as it is struck.
#[derive(Clone, Copy, Debug)]
pub struct Played<'a> {
    /// The rack that plays it, as a slot of the sound the note is struck against.
    pub rack: Slot,
    /// The lane it is written on, when it is written on one.
    pub lane: Option<LaneId>,
    pub tones: &'a Sounded,
    /// The controls of the rack set for this note alone.
    pub locks: &'a [Lock],
    pub seed: u32,
    /// Where on the transport it starts, in steps.
    pub position: f64,
}

/// A zone whose voices are watched as they render: `heard` is told the loudest each
/// module's output and each cable's signal was.
pub struct Watch<'a> {
    pub rack: RackId,
    pub zone: ZoneId,
    pub heard: &'a mut dyn FnMut(Watched, f32),
}

/// A note for a rack. Which of its instrument's zones play it is the instrument's
/// to say.
#[derive(Clone, Copy)]
struct Request<'a> {
    origin: fn(Seat) -> Origin,
    /// The key held down for it, when it is held by hand.
    key: Option<MidiNote>,
    note: MidiNote,
    velocity: f32,
    gate_seconds: f64,
    seed: u32,
    /// Where on the transport it starts, in steps, when it comes from the score.
    position: Option<f64>,
    locks: &'a [Lock],
}

/// A rack of the sound that has an instrument.
#[derive(Clone, Copy)]
struct Playable<'a> {
    id: RackId,
    slot: Slot,
    instrument: &'a Instrument,
}

impl<'a> Playable<'a> {
    fn of(sound: &'a Sound, rack: RackId) -> Option<Self> {
        Self::at(sound, sound.slot_of(rack)?)
    }

    fn at(sound: &'a Sound, slot: Slot) -> Option<Self> {
        let rack = sound.rack(slot)?;
        Some(Self {
            id: rack.id(),
            slot,
            instrument: rack.instrument()?,
        })
    }
}

/// The zones of an instrument one note plays, by where they are among its zones.
#[derive(Clone, Copy)]
struct Matched {
    zones: [usize; MOST_ZONES_A_NOTE_PLAYS],
    count: usize,
    /// The choke groups of those zones, a bit for each group's number.
    chokes: u16,
}

impl Matched {
    /// The zones `takes` accepts that a note on `note` at `velocity` plays.
    fn by(
        instrument: &Instrument,
        note: MidiNote,
        velocity: f32,
        takes: impl Fn(&Zone) -> bool,
    ) -> Self {
        let mut matched = Self {
            zones: [0; MOST_ZONES_A_NOTE_PLAYS],
            count: 0,
            chokes: 0,
        };
        for (index, (_, zone)) in instrument.zones().iter().enumerate() {
            let plays = takes(zone) && zone.matches(note.get(), velocity);
            if plays && matched.count < MOST_ZONES_A_NOTE_PLAYS {
                matched.zones[matched.count] = index;
                matched.count += 1;
                if let Some(group) = zone.choke_group() {
                    matched.chokes |= 1u16 << group.number();
                }
            }
        }
        matched
    }

    fn zones(&self) -> &[usize] {
        &self.zones[..self.count]
    }
}

/// The last frame of a voice that was taken while it sounded, fading out.
#[derive(Clone, Copy, Debug)]
struct Fade {
    origin: Origin,
    sample: [f32; 2],
    remaining: u16,
    total: u16,
}

/// The pitch a zone played one note at a time last reached.
#[derive(Clone, Copy, Debug)]
struct MonoPitch {
    seat: Seat,
    pitch: f64,
}

/// The voices.
///
/// Made once, with everything on the heap; nothing it does afterwards allocates.
pub struct Pool {
    voices: Box<[Voice]>,
    /// Which voices are sounding, in no order.
    sounding: Box<[u16]>,
    sounding_count: usize,
    /// Where the search for a silent voice starts.
    cursor: usize,
    fades: [Option<Fade>; FADES],
    fade_cursor: usize,
    keys: Box<[KeysDown]>,
    mono: Box<[Option<MonoPitch>]>,
    mono_cursor: usize,
    /// Whether the sound has been written anew since the voices last followed it.
    rewritten: bool,
}

impl Pool {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            voices: (0..VOICES).map(|_| Voice::idle(sample_rate)).collect(),
            sounding: vec![0; VOICES].into_boxed_slice(),
            sounding_count: 0,
            cursor: 0,
            fades: [None; FADES],
            fade_cursor: 0,
            keys: vec![KeysDown::NONE; MAX_INSTRUMENTS].into_boxed_slice(),
            mono: vec![None; MONO_MEMORY].into_boxed_slice(),
            mono_cursor: 0,
            rewritten: true,
        }
    }

    /// The voices that are sounding, each by its place in the pool.
    fn each_sounding(&self) -> impl Iterator<Item = usize> + '_ {
        let sounding = self.sounding[..self.sounding_count].iter();
        sounding.map(|&index| usize::from(index))
    }

    /// How many voices are sounding.
    pub fn sounding(&self) -> usize {
        self.each_sounding()
            .filter(|&index| self.voices[index].is_sounding())
            .count()
    }

    /// Stops every voice at once, and forgets every key held by hand and what zones
    /// last reached: a key that comes up afterwards hands its note to no other.
    pub fn clear(&mut self) {
        for voice in self.voices.iter_mut() {
            voice.stop();
        }
        self.sounding_count = 0;
        self.fades = [None; FADES];
        self.mono.fill(None);
        self.mono_cursor = 0;
        self.keys.fill(KeysDown::NONE);
    }

    /// Stops at once every voice that sounds something not in the song.
    fn stop_previews(&mut self) {
        let mut at = 0usize;
        while at < self.sounding_count {
            let index = usize::from(self.sounding[at]);
            let voice = &mut self.voices[index];
            if voice.origin() == Some(Origin::Preview) {
                voice.stop();
                self.sounding_count -= 1;
                self.sounding[at] = self.sounding[self.sounding_count];
            } else {
                at += 1;
            }
        }
        for fade in &mut self.fades {
            if fade.is_some_and(|fade| fade.origin == Origin::Preview) {
                *fade = None;
            }
        }
    }

    /// Stops whatever is being tried out, and nothing the score or a hand plays: what
    /// is not in the song stops at once, and a rack tried out rings out.
    pub fn stop_auditions(&mut self) {
        self.stop_previews();
        for at in 0..self.sounding_count {
            let voice = &mut self.voices[usize::from(self.sounding[at])];
            if voice.origin().is_some_and(Origin::is_audition) {
                voice.stop_audition();
            }
        }
    }

    /// Whether anything tried out is sounding and has not been told to stop.
    pub fn is_auditioning(&self) -> bool {
        self.each_sounding()
            .any(|index| self.voices[index].is_auditioning())
    }

    /// Lets go of every note held by a key, and forgets the keys.
    pub fn release_keys(&mut self) {
        for at in 0..self.sounding_count {
            let voice = &mut self.voices[usize::from(self.sounding[at])];
            if voice.key().is_some() {
                voice.force_release();
            }
        }
        self.keys.fill(KeysDown::NONE);
    }

    /// Takes up a sound that has been written anew: voices, held keys, remembered
    /// pitches and fades of racks it no longer has, or that no longer have an
    /// instrument, are dropped, and the voices that stay follow what is now written
    /// the next time they follow.
    pub fn rewritten(&mut self, sound: &Sound) {
        self.rewritten = true;
        let gone = |rack: RackId| Playable::of(sound, rack).is_none();
        for at in 0..self.sounding_count {
            let voice = &mut self.voices[usize::from(self.sounding[at])];
            if voice.seat().is_some_and(|seat| gone(seat.rack)) {
                voice.stop();
            }
        }
        for keys in self.keys.iter_mut() {
            if keys.rack().is_some_and(gone) {
                *keys = KeysDown::NONE;
            }
        }
        for remembered in self.mono.iter_mut() {
            if remembered.is_some_and(|mono| gone(mono.seat.rack)) {
                *remembered = None;
            }
        }
        for fade in &mut self.fades {
            let seat = fade.and_then(|fade| fade.origin.seat());
            if seat.is_some_and(|seat| gone(seat.rack)) {
                *fade = None;
            }
        }
    }

    fn mono_pitch(&self, seat: Seat) -> Option<f64> {
        let remembered = self.mono.iter().flatten();
        remembered
            .filter(|mono| mono.seat == seat)
            .map(|mono| mono.pitch)
            .next()
    }

    /// Remembers the pitch a zone reached: over what was remembered of it, else in a
    /// free place, else over the oldest.
    fn remember_mono_pitch(&mut self, seat: Seat, pitch: f64) {
        if !pitch.is_finite() {
            return;
        }
        let of_seat = |mono: &Option<MonoPitch>| mono.is_some_and(|mono| mono.seat == seat);
        let place = self.mono.iter().position(of_seat);
        let place = place.or_else(|| self.mono.iter().position(Option::is_none));
        let place = place.unwrap_or_else(|| {
            let oldest = self.mono_cursor % MONO_MEMORY;
            self.mono_cursor = self.mono_cursor.wrapping_add(1);
            oldest
        });
        self.mono[place] = Some(MonoPitch { seat, pitch });
    }

    fn count_sounding(&mut self, index: usize) {
        let tag = index as u16;
        let listed = self.sounding[..self.sounding_count].contains(&tag);
        if !listed && self.sounding_count < VOICES {
            self.sounding[self.sounding_count] = tag;
            self.sounding_count += 1;
        }
    }

    /// Keeps the last frame of a voice about to be taken, to fade it out.
    fn fade_out(&mut self, index: usize, sample_rate: f64) {
        let voice = &self.voices[index];
        let (Some(origin), sample) = (voice.origin(), voice.last_output()) else {
            return;
        };
        if sample[0].abs() < 1e-6 && sample[1].abs() < 1e-6 {
            return;
        }
        let frames = fade_frames(sample_rate);
        let at = self.fade_cursor % FADES;
        self.fade_cursor = (at + 1) % FADES;
        self.fades[at] = Some(Fade {
            origin,
            sample,
            remaining: frames,
            total: frames,
        });
    }

    /// The voice a new note takes: a silent one; else the quietest of those in their
    /// release that sound something in the song; else the oldest that does; else the
    /// oldest. A voice taken while it sounds is faded out.
    fn take_voice(&mut self, sample_rate: f64) -> usize {
        let silent = (0..VOICES)
            .map(|offset| (self.cursor + offset) % VOICES)
            .find(|&index| !self.voices[index].is_sounding());
        if let Some(index) = silent {
            self.cursor = (index + 1) % VOICES;
            return index;
        }

        let mut releasing: Option<(usize, f32, u32)> = None;
        let mut oldest_in_song: Option<(usize, u32)> = None;
        let mut oldest = (0usize, 0u32);
        for (index, voice) in self.voices.iter().enumerate() {
            let age = voice.age();
            if age >= oldest.1 {
                oldest = (index, age);
            }
            if voice.origin() == Some(Origin::Preview) {
                continue;
            }
            if oldest_in_song.is_none_or(|(_, oldest)| age >= oldest) {
                oldest_in_song = Some((index, age));
            }
            if voice.is_releasing() {
                let level = voice.level();
                let quieter = |(_, quietest, its_age): (usize, f32, u32)| {
                    level < quietest || (level == quietest && age > its_age)
                };
                if releasing.is_none_or(quieter) {
                    releasing = Some((index, level, age));
                }
            }
        }
        let index = releasing
            .map(|(index, _, _)| index)
            .or(oldest_in_song.map(|(index, _)| index))
            .unwrap_or(oldest.0);
        self.fade_out(index, sample_rate);
        self.cursor = (index + 1) % VOICES;
        index
    }

    /// Where the keys held on a rack are kept: where they already are, else a free
    /// place, else the first.
    fn keys_of(&mut self, rack: RackId) -> usize {
        let held = self.keys.iter().position(|keys| keys.rack() == Some(rack));
        let free = || self.keys.iter().position(|keys| keys.rack().is_none());
        let index = held.or_else(free).unwrap_or(0);
        if self.keys[index].rack() != Some(rack) {
            self.keys[index] = KeysDown::on(rack);
        }
        index
    }

    /// Cuts short every voice on a rack whose choke group is among `groups`.
    fn choke(&mut self, rack: RackId, groups: u16) {
        for at in 0..self.sounding_count {
            let voice = &mut self.voices[usize::from(self.sounding[at])];
            let on_rack = voice.seat().is_some_and(|seat| seat.rack == rack);
            let group = voice.choke_group().map_or(0, |group| group.number());
            if on_rack && group > 0 && groups & (1u16 << group) != 0 {
                voice.choke();
            }
        }
    }

    /// The voice a zone played one note at a time is sounding, for its next note to
    /// take over: one not yet in its release before one that is. Any other voice of
    /// the zone is let go. With it, whether the next note carries the envelopes on:
    /// the zone plays legato, and the voice's note is still held.
    fn mono_voice(&mut self, seat: Seat, legato: bool) -> Option<(usize, bool)> {
        let of_zone = |index: &usize| self.voices[*index].sounds(seat);
        let held = |index: &usize| of_zone(index) && !self.voices[*index].is_releasing();
        let taken = self
            .each_sounding()
            .find(held)
            .or_else(|| self.each_sounding().find(of_zone))?;
        for at in 0..self.sounding_count {
            let index = usize::from(self.sounding[at]);
            if index != taken && self.voices[index].sounds(seat) {
                self.voices[index].force_release();
            }
        }
        let voice = &self.voices[taken];
        Some((taken, legato && !voice.is_releasing() && voice.is_held()))
    }

    /// Plays one zone of an instrument for a note: on the voice the zone is sounding,
    /// when the zone is played one note at a time, and otherwise on a new one.
    fn strike_zone(&mut self, now: &Now<'_>, rack: Playable<'_>, index: usize, note: &Request<'_>) {
        let Some((id, zone)) = rack.instrument.zones().get(index) else {
            return;
        };
        let seat = Seat {
            rack: rack.id,
            zone: *id,
        };
        let sound = now.sound();
        let velocity = sanitize_sample(note.velocity).clamp(0.0, 1.0);
        let position = note.position.map(|at| now.score.lanes_at(at));
        let on_zone = (*id, zone);
        let given = Given::read(
            sound,
            rack.slot,
            rack.instrument,
            on_zone,
            position,
            note.locks,
        );

        let sample_rate = now.sample_rate;
        let gate_frames = note.key.is_none().then(|| {
            let frames = (note.gate_seconds.max(0.001) * sample_rate).round();
            frames.clamp(1.0, f64::from(u32::MAX)) as u32
        });
        let voices = given.playing().voice();
        let mono = voices.voice_mode == VoiceMode::Mono;
        let glides = mono && voices.glide_ms() > 0.0;
        let start = VoiceStart {
            note: note.note,
            velocity,
            gate_frames,
            seed: note.seed,
            clock_seconds: now.clock_seconds(),
            glide_from_pitch: glides.then(|| self.mono_pitch(seat)).flatten(),
        };
        let taken_over = mono.then(|| self.mono_voice(seat, voices.legato)).flatten();
        let (at, take_over) = match taken_over {
            Some((at, legato)) => (at, Some(legato)),
            None => (self.take_voice(sample_rate), None),
        };

        let strike = Strike {
            origin: (note.origin)(seat),
            zone,
            samples: SampleSource::Rack {
                rack: seat.rack,
                zone: seat.zone,
            },
            given,
            key: note.key,
            start,
            sample_rate,
            bpm: now.bpm,
            take_over,
        };
        let moved = Moved {
            sound,
            bank: now.samples,
            slot: rack.slot,
            seat,
            position,
            locks: note.locks,
        };
        let voice = &mut self.voices[at];
        voice.strike(&strike, Some(&moved));
        let reached = voice.target_pitch();
        if mono {
            self.remember_mono_pitch(seat, reached);
        }
        self.count_sounding(at);
    }

    /// Lets a key up on a rack, or lets go of it because it is struck again. A zone
    /// played one note at a time falls back to the last key still held that plays
    /// it, unless it is one of `struck_again`, which the new note is about to take.
    /// Every other voice the key holds goes into its release, as all of them do on a
    /// rack that can no longer be played.
    fn retire_key(
        &mut self,
        now: &Now<'_>,
        (id, rack): (RackId, Option<Playable<'_>>),
        key: MidiNote,
        keys: usize,
        struck_again: &[usize],
        serial: &mut u32,
    ) {
        let mut fall_back = [(0usize, key, 0.0_f32); MOST_ZONES_A_NOTE_PLAYS];
        let mut falling = 0usize;
        for at in 0..self.sounding_count {
            let voice = &mut self.voices[usize::from(self.sounding[at])];
            let held_by_key = voice.key() == Some(key);
            let Some(seat) = voice.seat().filter(|seat| seat.rack == id && held_by_key) else {
                continue;
            };
            let heard = rack.and_then(|rack| {
                let zones = rack.instrument.zones().iter().enumerate();
                zones
                    .map(|(index, (id, zone))| (index, *id, zone))
                    .find(|&(_, id, zone)| id == seat.zone && rack.instrument.zone_audible(zone))
            });
            if let Some((index, _, zone)) = heard {
                if zone.playing().voice().voice_mode == VoiceMode::Mono {
                    if struck_again.contains(&index) {
                        continue;
                    }
                    let other = |held: MidiNote, velocity: f32| {
                        held != key && zone.matches(held.get(), velocity)
                    };
                    let last = self.keys[keys].last(other);
                    if let (Some((held, velocity)), true) = (last, falling < fall_back.len()) {
                        fall_back[falling] = (index, held, velocity);
                        falling += 1;
                        continue;
                    }
                }
            }
            voice.lift();
        }

        let Some(rack) = rack else {
            return;
        };
        for &(index, held, velocity) in &fall_back[..falling] {
            *serial = serial.wrapping_add(1);
            let note = Request {
                origin: Origin::Live,
                key: Some(held),
                note: held,
                velocity,
                gate_seconds: KEY_SECONDS,
                seed: *serial,
                position: None,
                locks: &[],
            };
            self.strike_zone(now, rack, index, &note);
        }
    }

    /// Plays a note on a rack: on every zone of its instrument that is heard and
    /// answers to it, after choking what those zones choke, so that zones struck
    /// together do not choke one another.
    fn strike(&mut self, now: &Now<'_>, rack: Playable<'_>, note: &Request<'_>) {
        let velocity = sanitize_sample(note.velocity).clamp(0.0, 1.0);
        let heard = |zone: &Zone| rack.instrument.zone_audible(zone);
        let matched = Matched::by(rack.instrument, note.note, velocity, heard);
        if let Some(key) = note.key {
            let keys = self.keys_of(rack.id);
            self.keys[keys].press(key, velocity);
            let mut serial = note.seed;
            self.retire_key(
                now,
                (rack.id, Some(rack)),
                key,
                keys,
                matched.zones(),
                &mut serial,
            );
        }
        if matched.count == 0 {
            return;
        }
        if matched.chokes != 0 {
            self.choke(rack.id, matched.chokes);
        }
        for (layer, &index) in matched.zones().iter().enumerate() {
            let layered = Request {
                velocity,
                seed: mix_seed(note.seed, layer as u32),
                ..*note
            };
            self.strike_zone(now, rack, index, &layered);
        }
    }

    /// Plays a note of the score, every tone of it.
    pub fn play(&mut self, now: &Now<'_>, played: &Played<'_>) {
        let Some(rack) = Playable::at(now.sound(), played.rack) else {
            return;
        };
        let step_seconds = now.bpm.step_seconds();
        for (index, tone) in played.tones.iter().enumerate() {
            let seed = match index as u32 {
                0 => played.seed,
                index => played
                    .seed
                    .wrapping_add(index.wrapping_mul(SECONDARY_WEYL_SALT_32)),
            };
            let note = Request {
                origin: Origin::Score,
                key: None,
                note: tone.pitch,
                velocity: tone.velocity.as_f32(),
                gate_seconds: step_seconds * f64::from(tone.gate.as_f32()),
                seed,
                position: Some(played.position),
                locks: played.locks,
            };
            self.strike(now, rack, &note);
        }
    }

    /// Puts a key down on a rack.
    pub fn key_down(
        &mut self,
        now: &Now<'_>,
        rack: RackId,
        key: MidiNote,
        velocity: f32,
        seed: u32,
    ) {
        let Some(rack) = Playable::of(now.sound(), rack) else {
            return;
        };
        let note = Request {
            origin: Origin::Live,
            key: Some(key),
            note: key,
            velocity: velocity * KEY_VELOCITY,
            gate_seconds: KEY_SECONDS,
            seed,
            position: None,
            locks: &[],
        };
        self.strike(now, rack, &note);
    }

    /// Lets a key up on a rack. `serial` seeds the notes zones fall back to, and is
    /// moved on for each.
    pub fn key_up(&mut self, now: &Now<'_>, rack: RackId, key: MidiNote, serial: &mut u32) {
        let keys = self.keys_of(rack);
        self.keys[keys].lift(key);
        let playable = Playable::of(now.sound(), rack);
        self.retire_key(now, (rack, playable), key, keys, &[], serial);
    }

    /// Plays a short note on a rack by hand, with no key to hold it.
    pub fn hit(&mut self, now: &Now<'_>, rack: RackId, note: MidiNote, velocity: f32, seed: u32) {
        let Some(rack) = Playable::of(now.sound(), rack) else {
            return;
        };
        let note = Request {
            origin: Origin::Live,
            key: None,
            note,
            velocity,
            gate_seconds: HIT_SECONDS,
            seed,
            position: None,
            locks: &[],
        };
        self.strike(now, rack, &note);
    }

    /// Tries a rack of the song out, in place of whatever was being tried out. Every
    /// zone that answers plays, silenced or not, each held long enough to open.
    pub fn audition(
        &mut self,
        now: &Now<'_>,
        rack: RackId,
        note: MidiNote,
        velocity: f32,
        seed: u32,
    ) {
        self.stop_auditions();
        let Some(rack) = Playable::of(now.sound(), rack) else {
            return;
        };
        let struck = sanitize_sample(velocity).clamp(0.0, 1.0);
        let matched = Matched::by(rack.instrument, note, struck, |_| true);
        if matched.count == 0 {
            return;
        }
        if matched.chokes != 0 {
            self.choke(rack.id, matched.chokes);
        }
        for (layer, &index) in matched.zones().iter().enumerate() {
            let zone = rack.instrument.zones().get(index);
            let layered = Request {
                origin: Origin::Audition,
                key: None,
                note,
                velocity: (struck * AUDITION_VELOCITY).clamp(0.0, 1.0),
                gate_seconds: zone.map_or(0.5, |(_, zone)| audition_seconds(zone)),
                seed: mix_seed(seed, layer as u32),
                position: None,
                locks: &[],
            };
            self.strike_zone(now, rack, index, &layered);
        }
    }

    /// Strikes a zone that is not in the song on a voice of the preview.
    fn preview(&mut self, now: &Now<'_>, zone: &Zone, common: Common, start: VoiceStart) {
        let at = self.take_voice(now.sample_rate);
        let strike = Strike {
            origin: Origin::Preview,
            zone,
            samples: SampleSource::Preview,
            given: Given::written(common, zone),
            key: None,
            start,
            sample_rate: now.sample_rate,
            bpm: now.bpm,
            take_over: None,
        };
        self.voices[at].strike(&strike, None);
        self.count_sounding(at);
    }

    /// Tries out a sample by itself, in place of whatever was being tried out: `zone`
    /// plays the sample the preview holds, on `note`, until the sample ends.
    pub fn audition_sample(&mut self, now: &Now<'_>, zone: &Zone, note: MidiNote, seed: u32) {
        self.stop_auditions();
        let start = VoiceStart {
            note,
            velocity: PREVIEW_VELOCITY,
            gate_frames: None,
            seed,
            clock_seconds: now.clock_seconds(),
            glide_from_pitch: None,
        };
        self.preview(now, zone, Common::default(), start);
    }

    /// Tries out an instrument that is not in the song, in place of whatever was
    /// being tried out. Every zone that answers plays, and when none does the first
    /// zone plays its own root.
    pub fn audition_instrument(
        &mut self,
        now: &Now<'_>,
        instrument: &Instrument,
        note: MidiNote,
        velocity: f32,
        seed: u32,
    ) {
        self.stop_auditions();
        let matched = Matched::by(instrument, note, velocity, |_| true);
        let answered = matched.count > 0;
        let first = [0usize];
        let zones = if answered { matched.zones() } else { &first };
        for (layer, &index) in zones.iter().enumerate() {
            let Some((_, zone)) = instrument.zones().get(index) else {
                continue;
            };
            let seconds = audition_seconds(zone) * now.sample_rate;
            let gate_frames = seconds.round().clamp(1.0, f64::from(u32::MAX)) as u32;
            let root = MidiNote::nearest(i32::from(zone.playing().root_midi()));
            let start = VoiceStart {
                note: if answered { note } else { root },
                velocity,
                gate_frames: Some(gate_frames),
                seed: mix_seed(seed, layer as u32),
                clock_seconds: now.clock_seconds(),
                glide_from_pitch: None,
            };
            self.preview(now, zone, instrument.common(), start);
        }
    }

    /// Has the sounding voices follow the sound: the tempo; what is written to their
    /// instruments and zones, when the sound has been written anew
    /// ([`Self::rewritten`]); and what the lanes on their racks have moved to at
    /// `position` on the transport, in steps.
    pub fn follow(&mut self, score: &Score, position: f64, bpm: Bpm) {
        let rewritten = std::mem::take(&mut self.rewritten);
        let sound = score.sound();
        let position = score.lanes_at(position);
        for at in 0..self.sounding_count {
            let voice = &mut self.voices[usize::from(self.sounding[at])];
            if !voice.is_sounding() {
                continue;
            }
            voice.set_bpm(bpm);
            let Some(rack) = voice.seat().and_then(|seat| Playable::of(sound, seat.rack)) else {
                continue;
            };
            let moved = sound.params().iter().any(|lane| lane.at.rack == rack.slot);
            if rewritten || moved {
                voice.follow(&Following {
                    sound,
                    slot: rack.slot,
                    instrument: rack.instrument,
                    position,
                    rewritten,
                });
            }
        }
    }

    /// Renders up to [`AUDIO_SUB_BLOCK_FRAMES`] frames of every sounding voice into
    /// `out`, rack by rack, with the fading last frames of voices that were taken.
    ///
    /// Something tried out on a rack whose instrument the sound says is not heard
    /// goes to the preview instead, and is still shown on the rack's scope. `watch`
    /// names a zone whose voices tell what each module and cable carried.
    pub fn render(
        &mut self,
        sound: &Sound,
        samples: Samples<'_>,
        frames: usize,
        out: &mut Block,
        mut watch: Option<Watch<'_>>,
    ) {
        let frames = frames.min(AUDIO_SUB_BLOCK_FRAMES);
        out.clear();
        if frames == 0 {
            return;
        }

        let mut at = 0usize;
        while at < self.sounding_count {
            let index = usize::from(self.sounding[at]);
            let voice = &mut self.voices[index];
            let Some(origin) = voice.origin() else {
                self.sounding_count -= 1;
                self.sounding[at] = self.sounding[self.sounding_count];
                continue;
            };
            let slot = origin.seat().and_then(|seat| sound.slot_of(seat.rack));
            match (origin.seat(), slot) {
                (Some(seat), Some(slot)) => {
                    let watched: Option<&mut dyn FnMut(Watched, f32)> = match watch.as_mut() {
                        Some(watch) if watch.rack == seat.rack && watch.zone == seat.zone => {
                            Some(&mut *watch.heard)
                        }
                        _ => None,
                    };
                    let cued = origin.is_audition() && !sound.heard().plays(seat.rack);
                    let (into, scope) = out.rack(slot, cued, frames);
                    voice.render(samples, into, scope, watched);
                }
                // A rack the sound no longer has can be heard nowhere.
                (Some(_), None) => voice.stop(),
                (None, _) => voice.render(samples, out.preview(frames), None, None),
            }
            if voice.is_sounding() {
                at += 1;
                continue;
            }
            // A zone played one note at a time glides its next note from where this
            // one ended.
            if let (Some(seat), true) = (origin.seat(), voice.is_mono()) {
                let reached = voice.pitch();
                self.remember_mono_pitch(seat, reached);
            }
            self.sounding_count -= 1;
            self.sounding[at] = self.sounding[self.sounding_count];
        }

        for held in &mut self.fades {
            let Some(fade) = held.as_mut() else {
                continue;
            };
            let seat = fade.origin.seat();
            let slot = seat.map(|seat| sound.slot_of(seat.rack));
            let plays = seat.is_some_and(|seat| sound.heard().plays(seat.rack));
            let per_frame = 1.0 / f32::from(fade.total.max(1));
            let steps = frames.min(usize::from(fade.remaining));
            let fading = |fade: &mut Fade| {
                let gain = f32::from(fade.remaining) * per_frame;
                fade.remaining -= 1;
                [fade.sample[0] * gain, fade.sample[1] * gain]
            };
            match slot {
                Some(Some(slot)) => {
                    let cued = fade.origin.is_audition() && !plays;
                    let (into, mut scope) = out.rack(slot, cued, frames);
                    for (at, frame) in into.iter_mut().enumerate().take(steps) {
                        let [left, right] = fading(fade);
                        if let Some(scope) = scope.as_deref_mut() {
                            scope[at] += stereo_mid([left, right]);
                        }
                        frame[0] += left;
                        frame[1] += right;
                    }
                }
                Some(None) => fade.remaining = 0,
                None => {
                    for frame in out.preview(frames).iter_mut().take(steps) {
                        let [left, right] = fading(fade);
                        frame[0] += left;
                        frame[1] += right;
                    }
                }
            }
            if fade.remaining == 0 {
                *held = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modular_voice::fixture::{
        adjust, build_zone, cable, default_synth_zone, module, sample, sampler,
    };
    use crate::voices::fixture::{
        key, listen, now, rack, slot, song, sound, zone_gone_after, KIT, LEAD, RATE,
    };
    use cadence_dsp::sampler_voice::SampleLoopMode;
    use cadence_playback::score::Score;
    use cadence_sound::instrument::{InPort, KeyRange, OutModule, SamplerParams, VelocityRange};
    use cadence_sound::mixer::Rack;
    use cadence_sound::sample::ModuleSampleKey;

    /// Renders one frame and gives a rack's sound and its scope.
    type OneFrame<'a> = dyn FnMut(&mut Pool, &Score, RackId) -> ([f32; 2], f32) + 'a;

    /// Two synths that answer to every key and ring for two seconds.
    fn two_synths() -> Score {
        let synth = || Instrument::of(zone_gone_after(2_000.0));
        let racks = vec![rack(LEAD, "Lead", synth()), rack(KIT, "Other", synth())];
        song(sound(racks, 4)).finish().unwrap()
    }

    /// Whether a voice of the pool is held by this key on this rack.
    fn holds(pool: &Pool, rack: RackId, note: u8) -> bool {
        let held = |voice: &Voice| {
            voice.key() == Some(key(note)) && voice.seat().is_some_and(|seat| seat.rack == rack)
        };
        pool.voices.iter().any(held)
    }

    /// A pool with every voice but `spare` held by a key: the lead's keys from the
    /// bottom first, a block apart, so that each is older than the next.
    fn full_but(score: &Score, bank: &SampleBank, spare: usize) -> Pool {
        let mut pool = Pool::new(RATE);
        for voice in 0..VOICES - spare {
            let (on, note) = if voice < 128 {
                (LEAD, voice)
            } else {
                (KIT, voice - 128)
            };
            pool.key_down(&now(score, bank), on, key(note as u8), 1.0, voice as u32);
            listen(&mut pool, score, 64);
        }
        assert_eq!(pool.sounding(), VOICES - spare);
        pool
    }

    #[test]
    fn with_every_voice_held_a_new_note_takes_the_oldest_and_fades_it_out() {
        let (score, bank) = (two_synths(), SampleBank::default());
        let mut pool = full_but(&score, &bank, 0);
        assert!(holds(&pool, LEAD, 0) && pool.fades.iter().all(Option::is_none));

        pool.hit(&now(&score, &bank), KIT, key(60), 1.0, 999);
        assert_eq!(pool.sounding(), VOICES);
        assert!(!holds(&pool, LEAD, 0) && holds(&pool, LEAD, 1));

        // The last frame of the voice that was taken fades out on its own rack, over
        // two milliseconds.
        let fade = pool.fades.iter().flatten().next().unwrap();
        assert_eq!(fade.origin.seat().map(|seat| seat.rack), Some(LEAD));
        assert_eq!((fade.total, fade.remaining), (96, 96));
        listen(&mut pool, &score, 64);
        assert_eq!(pool.fades.iter().flatten().next().unwrap().remaining, 32);
        listen(&mut pool, &score, 64);
        assert!(pool.fades.iter().all(Option::is_none));
    }

    #[test]
    fn a_taken_voice_fades_from_its_last_frame_on_its_own_rack_wherever_that_rack_goes() {
        // The lead loops a sample that is 0.8 on the left and 0.2 on the right. The
        // other rack's notes wait a tenth of a second before they speak.
        let looping = SamplerParams {
            root_midi: 60,
            sample_end: 512,
            loop_mode: SampleLoopMode::Forward,
            loop_end: 512,
            one_shot: false,
            ..SamplerParams::default()
        };
        let lead = build_zone(
            vec![
                module(1, "Smp", sampler(Some("./dc.wav"), looping)),
                module(2, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![cable(1, 1, 2, InPort::In, 1.0)],
        );
        let mut late = zone_gone_after(20.0);
        adjust(&mut late, 4, |kind| {
            if let ModuleKind::Env(amp) = kind {
                amp.delay_ms = 100.0;
            }
        });
        let racks = || {
            let lead = rack(LEAD, "Lead", Instrument::of(lead.clone()));
            [lead, rack(KIT, "Late", Instrument::of(late.clone()))]
        };
        let song_of = |racks: Vec<Rack>| song(sound(racks, 4)).finish().unwrap();
        let score = song_of(racks().into());
        let key_of_sample = ModuleSampleKey {
            rack: LEAD,
            zone: ZoneId::FIRST,
            module: cadence_id::id!(ModuleId(1)),
        };
        let dc = sample(48_000, vec![0.8; 512].into(), Some(vec![0.2; 512].into()));
        let bank = SampleBank::from([(key_of_sample, dc)]);
        let samples = Samples {
            bank: &bank,
            preview: None,
        };
        let mut block = Block::new();
        // One frame of a rack: its sound and its scope.
        let mut frame = |pool: &mut Pool, score: &Score, rack: RackId| {
            pool.render(score.sound(), samples, 1, &mut block, None);
            let slot = slot(score, rack);
            let sound = block.sound(slot).map_or([0.0; 2], |sound| sound[0]);
            (sound, block.scope(slot).map_or(0.0, |scope| scope[0]))
        };
        // The lead holds a note, and then every voice is asked for by the other rack.
        let taken = |pool: &mut Pool, frame: &mut OneFrame<'_>| {
            pool.key_down(&now(&score, &bank), LEAD, key(60), 1.0, 1);
            let mut last = ([0.0; 2], 0.0);
            for _ in 0..64 {
                last = frame(pool, &score, LEAD);
            }
            for note in 0..VOICES {
                pool.hit(&now(&score, &bank), KIT, key(60), 1.0, note as u32);
            }
            let on_lead = |voice: &Voice| voice.seat().is_some_and(|seat| seat.rack == LEAD);
            assert!(!pool.voices.iter().any(on_lead));
            last
        };

        let mut pool = Pool::new(RATE);
        let (before, scope) = taken(&mut pool, &mut frame);
        assert!(before[0] > 0.2 && before[0] > before[1] * 2.0, "{before:?}");
        assert!((scope - stereo_mid(before)).abs() < 1e-6);

        // Two milliseconds: from the frame the voice was taken on, down steadily, the
        // scope showing what the rack sounds, and then nothing at all.
        let mut above = f32::INFINITY;
        for at in 0..96 {
            let (sound, scope) = frame(&mut pool, &score, LEAD);
            assert!(
                scope > 0.0 && scope < above,
                "frame {at}: {scope} after {above}"
            );
            assert!((scope - stereo_mid(sound)).abs() < 1e-6, "frame {at}");
            if at == 0 {
                assert!((scope - stereo_mid(before)).abs() < 1e-5);
            }
            above = scope;
        }
        assert_eq!(frame(&mut pool, &score, LEAD), ([0.0; 2], 0.0));

        // The racks change places while a fade runs: it stays with its rack.
        pool.clear();
        taken(&mut pool, &mut frame);
        let [lead, other] = racks();
        let turned = song_of(vec![other.clone(), lead]);
        pool.rewritten(turned.sound());
        let (sound, scope) = frame(&mut pool, &turned, LEAD);
        assert!(scope > 0.0 && (scope - stereo_mid(sound)).abs() < 1e-6);

        // The rack is taken out: the fade goes with it when the pool is told, and is
        // dropped when it is rendered into a sound without the rack untold.
        let alone = song_of(vec![other]);
        pool.rewritten(alone.sound());
        assert!(pool.fades.iter().all(Option::is_none));
        pool.clear();
        taken(&mut pool, &mut frame);
        assert!(pool.fades.iter().any(Option::is_some));
        assert_eq!(frame(&mut pool, &alone, KIT), ([0.0; 2], 0.0));
        assert!(pool.fades.iter().all(Option::is_none));
    }

    #[test]
    fn a_zone_tried_out_is_held_while_its_slowest_envelope_opens_and_a_little_longer() {
        let opening_in = |delay_ms: f32, attack_ms: f32| {
            let mut zone = default_synth_zone();
            adjust(&mut zone, 4, |kind| {
                if let ModuleKind::Env(amp) = kind {
                    amp.delay_ms = delay_ms;
                    amp.attack_ms = attack_ms;
                }
            });
            audition_seconds(&zone)
        };
        assert!((opening_in(0.0, 700.0) - 1.0).abs() < 1e-6);
        assert!((opening_in(200.0, 500.0) - 1.0).abs() < 1e-6);
        // Never less than half a second, and never more than three.
        assert_eq!(opening_in(0.0, 1.0), 0.5);
        assert_eq!(opening_in(500.0, 4_000.0), 3.0);
    }

    #[test]
    fn a_voice_in_its_release_is_taken_before_one_that_is_held() {
        let (score, bank) = (two_synths(), SampleBank::default());
        let mut pool = full_but(&score, &bank, 0);
        let mut serial = 0;
        pool.key_up(&now(&score, &bank), KIT, key(50), &mut serial);
        listen(&mut pool, &score, 64);
        let releasing = pool.voices.iter().filter(|voice| voice.is_releasing());
        assert_eq!(releasing.count(), 1);

        pool.hit(&now(&score, &bank), KIT, key(60), 1.0, 999);
        assert!(holds(&pool, LEAD, 0));
        assert!(pool.voices.iter().all(|voice| !voice.is_releasing()));
        assert_eq!(pool.sounding(), VOICES);
    }

    #[test]
    fn what_is_tried_out_apart_from_the_song_is_the_last_to_be_taken() {
        let (score, bank) = (two_synths(), SampleBank::default());
        let mut pool = Pool::new(RATE);
        // The oldest voice of all is the preview's.
        pool.audition_sample(&now(&score, &bank), &default_synth_zone(), key(60), 1);
        listen(&mut pool, &score, 64);
        for voice in 0..VOICES - 1 {
            let (on, note) = if voice < 128 {
                (LEAD, voice)
            } else {
                (KIT, voice - 128)
            };
            pool.key_down(&now(&score, &bank), on, key(note as u8), 1.0, voice as u32);
            listen(&mut pool, &score, 64);
        }
        pool.hit(&now(&score, &bank), KIT, key(127), 1.0, 999);
        assert!(pool.is_auditioning());
        assert!(!holds(&pool, LEAD, 0));
    }

    #[test]
    fn a_silent_voice_is_taken_before_any_that_sounds() {
        let (score, bank) = (two_synths(), SampleBank::default());
        let mut pool = full_but(&score, &bank, 1);
        pool.hit(&now(&score, &bank), LEAD, key(60), 1.0, 999);
        assert_eq!(pool.sounding(), VOICES);
        assert!(holds(&pool, LEAD, 0) && pool.fades.iter().all(Option::is_none));
    }

    #[test]
    fn a_key_struck_again_moves_between_layers_and_each_layer_falls_back_to_a_key_it_holds() {
        // A soft layer and a hard one, each played one note at a time, legato.
        let layer = |low: f32, high: f32| {
            let mut zone = zone_gone_after(20.0);
            let voice = zone.playing().voice().with_voice_mode(VoiceMode::Mono);
            zone.set_voice(voice.with_legato(true));
            zone.set_velocities(VelocityRange::new(low, high).unwrap());
            zone
        };
        let (soft, hard) = (ZoneId::FIRST, cadence_id::id!(ZoneId(2)));
        let layers = |keys: KeyRange| {
            let mut soft_zone = layer(0.0, 0.5);
            soft_zone.set_keys(keys);
            let zones = vec![(soft, soft_zone), (hard, layer(0.5, 1.0))];
            let lead = rack(LEAD, "Lead", Instrument::new(None, zones).unwrap());
            song(sound(vec![lead], 4)).finish().unwrap()
        };
        let score = layers(KeyRange::ALL);
        let bank = SampleBank::default();
        let at = now(&score, &bank);
        let held = |pool: &Pool| {
            let held = pool.voices.iter().filter(|voice| !voice.is_releasing());
            let mut keys: Vec<(ZoneId, u8)> = held
                .filter_map(|voice| Some((voice.seat()?.zone, voice.key()?.get())))
                .collect();
            keys.sort_unstable();
            keys
        };
        let mut pool = Pool::new(RATE);

        // A key is scaled to nine tenths before a layer is chosen for it.
        pool.key_down(&at, LEAD, key(60), 0.4, 1);
        assert_eq!(held(&pool), [(soft, 60)]);
        listen(&mut pool, &score, 64);
        let level = |pool: &Pool| pool.voices.iter().map(Voice::level).fold(0.0, f32::max);
        let before = level(&pool);
        assert!(before > 0.0);

        // Struck again in the same layer, its envelopes carry on.
        pool.key_down(&at, LEAD, key(60), 0.4, 2);
        assert_eq!(level(&pool), before);
        assert_eq!((held(&pool), pool.sounding()), (vec![(soft, 60)], 1));

        // Struck harder, it moves to the hard layer.
        pool.key_down(&at, LEAD, key(60), 0.9, 3);
        assert_eq!(held(&pool), [(hard, 60)]);
        let mut serial = 3;
        pool.key_up(&at, LEAD, key(60), &mut serial);
        assert!(held(&pool).is_empty());

        // 0.52 is in the soft layer only once it is scaled.
        pool.key_down(&at, LEAD, key(62), 0.52, 4);
        pool.key_down(&at, LEAD, key(60), 0.4, 5);
        assert_eq!(held(&pool), [(soft, 60)]);
        // The key moves to the hard layer, and the soft one falls back to the key it
        // still holds.
        pool.key_down(&at, LEAD, key(60), 0.9, 6);
        assert_eq!(held(&pool), [(soft, 62), (hard, 60)]);
        let mut serial = 7;
        pool.key_up(&at, LEAD, key(60), &mut serial);
        assert_eq!(held(&pool), [(soft, 62)]);

        // The soft layer is written to stop below the key it holds: struck again, the
        // key is let go and nothing answers.
        let narrowed = layers(KeyRange::new(0, 61).unwrap());
        pool.rewritten(narrowed.sound());
        pool.key_down(&now(&narrowed, &bank), LEAD, key(62), 0.4, 8);
        assert!(held(&pool).is_empty());
    }

    #[test]
    fn a_zone_played_one_note_at_a_time_glides_from_where_its_last_note_ended() {
        let mut gliding = zone_gone_after(20.0);
        let voice = gliding.playing().voice().with_voice_mode(VoiceMode::Mono);
        gliding.set_voice(voice.with_glide_ms(200.0).unwrap());
        let racks = vec![rack(LEAD, "Lead", Instrument::of(gliding))];
        let score = song(sound(racks, 4)).finish().unwrap();
        let bank = SampleBank::default();
        let seat = Seat {
            rack: LEAD,
            zone: ZoneId::FIRST,
        };

        let pitches = |pool: &Pool| {
            let mut sounding = pool.voices.iter().filter(|voice| voice.is_sounding());
            let voice = sounding.next().unwrap();
            (voice.pitch(), voice.target_pitch())
        };
        let mut pool = Pool::new(RATE);
        assert_eq!(pool.mono_pitch(seat), None);
        // The first note has nowhere to glide from.
        pool.hit(&now(&score, &bank), LEAD, key(48), 1.0, 1);
        assert_eq!(pitches(&pool), (48.0, 48.0));
        assert_eq!(pool.mono_pitch(seat), Some(48.0));
        listen(&mut pool, &score, 48_000);
        assert_eq!(pool.sounding(), 0);

        // The next note starts from the pitch the last one ended on, on a voice from
        // rest, and is remembered by the pitch it is going to.
        pool.hit(&now(&score, &bank), LEAD, key(60), 1.0, 2);
        assert_eq!(pitches(&pool), (48.0, 60.0));
        assert_eq!(pool.mono_pitch(seat), Some(60.0));

        // Cleared, the voices remember no pitch, and a note starts on its own.
        pool.clear();
        assert_eq!(pool.mono_pitch(seat), None);
        pool.hit(&now(&score, &bank), LEAD, key(48), 1.0, 3);
        assert_eq!(pitches(&pool), (48.0, 48.0));

        // A sound without the rack forgets it.
        let other = vec![rack(KIT, "Other", Instrument::of(zone_gone_after(20.0)))];
        let other = song(sound(other, 4)).finish().unwrap();
        pool.rewritten(other.sound());
        assert_eq!(pool.mono_pitch(seat), None);
    }
}
