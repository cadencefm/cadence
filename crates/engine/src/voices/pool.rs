//! The pool of voices: which voice a note takes, what it chokes and what it takes
//! over, the keys held by hand, and the voices' sound rack by rack.

use super::block::Block;
use super::given::Given;
use super::keys::KeysDown;
use super::voice::{Following, Moved, Origin, Seat, Strike, Voice};
use crate::lanes::LanePos;
use crate::modular_voice::{SampleSource, Samples, Struck, VoiceStart, Watched};
use cadence_dsp::env::HoldDecayEnv;
use cadence_dsp::fade::{FAST_RELEASE_MS, TAIL_SILENCE_FLOOR};
use cadence_dsp::finite::sanitize_clamp;
use cadence_dsp::float::Float;
use cadence_dsp::gain::stereo_mid;
use cadence_dsp::noise::{mix_seed, SECONDARY_WEYL_SALT_32};
use cadence_dsp::rate::{sanitize_sample_rate, AUDIO_SUB_BLOCK_FRAMES};
use cadence_dsp::smooth::Pace;
use cadence_dsp::tempo::Bpm;
use cadence_id::{LaneId, RackId, ZoneId};
use cadence_notation::note::MidiNote;
use cadence_playback::samples::SampleBank;
use cadence_playback::score::{Lock, Score, Sounded};
use cadence_playback::sound::{Slot, Sound};
use cadence_sound::instrument::{Common, Instrument, VoiceMode, Zone, MAX_ZONES};
use cadence_sound::mixer::{Rack, MAX_INSTRUMENTS, MAX_RACKS};
use cadence_sound::sample::SampleData;
use std::num::NonZeroUsize;
use std::sync::Arc;

/// How many voices sound at once.
pub const VOICES: usize = 256;
/// How many zones played one note at a time have the pitch they last reached
/// remembered, for the next note to glide from.
const MONO_MEMORY: usize = MAX_INSTRUMENTS * 4;

/// What a note is struck against.
#[derive(Clone, Copy)]
pub struct Now<'a> {
    pub score: &'a Score,
    pub samples: &'a SampleBank,
    pub bpm: Bpm,
    /// How many frames have been rendered since the engine started, which is where
    /// whatever runs free of the notes is in its cycle.
    pub frames: u64,
}

impl Now<'_> {
    fn sound(&self) -> &Sound {
        self.score.sound()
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

/// How long a note is held.
#[derive(Clone, Copy, Debug)]
enum Hold {
    /// Until the key held down for it comes up.
    Key(MidiNote),
    /// For so many seconds.
    For(f64),
}

impl Hold {
    const fn key(self) -> Option<MidiNote> {
        match self {
            Self::Key(key) => Some(key),
            Self::For(_) => None,
        }
    }
}

/// A note for a rack. Which of its instrument's zones play it is the instrument's
/// to say.
#[derive(Clone, Copy)]
struct Request<'a> {
    origin: fn(Seat) -> Origin,
    hold: Hold,
    note: MidiNote,
    velocity: Struck,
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

/// One zone of a rack about to play a note: where it sits, the note, and what the
/// instrument and the zone give the note there.
#[derive(Clone, Copy)]
struct Layer<'a, 'r> {
    seat: Seat,
    slot: Slot,
    zone: &'a Zone,
    note: Request<'r>,
    /// Where on the lanes the note starts, when it comes from the score.
    position: Option<f64>,
    given: Given,
}

impl<'a, 'r> Layer<'a, 'r> {
    /// The zone at `index` among the rack's, playing the note `note` makes for it.
    fn of(
        now: &Now<'_>,
        rack: Playable<'a>,
        index: usize,
        note: impl FnOnce(&Zone) -> Request<'r>,
    ) -> Option<Self> {
        let (id, zone) = rack.instrument.zones().get(index)?;
        let note = note(zone);
        let position = note.position.map(|at| now.score.lanes_at(at));
        let (sound, on_zone) = (now.sound(), (*id, zone));
        let given = Given::read(
            sound,
            rack.slot,
            rack.instrument,
            on_zone,
            position,
            note.locks,
        );
        let seat = Seat {
            rack: rack.id,
            zone: *id,
        };
        Some(Self {
            seat,
            slot: rack.slot,
            zone,
            note,
            position,
            given,
        })
    }

    /// Whether the zone plays the note one note at a time, on the voice it is
    /// sounding when it is sounding one.
    fn is_mono(&self) -> bool {
        self.given.playing().voice().voice_mode == VoiceMode::Mono
    }
}

/// The zones of an instrument one note plays, by where they are among its zones: every
/// zone that answers it, of the most an instrument holds.
#[derive(Clone, Copy)]
struct Matched {
    zones: [usize; MAX_ZONES],
    count: usize,
    /// The choke groups of those zones, a bit for each group's number.
    chokes: u16,
}

impl Matched {
    /// The zones `takes` accepts that a note on `note` struck as hard as `velocity`
    /// plays.
    fn by(
        instrument: &Instrument,
        note: MidiNote,
        velocity: Struck,
        takes: impl Fn(&Zone) -> bool,
    ) -> Self {
        let mut matched = Self {
            zones: [0; MAX_ZONES],
            count: 0,
            chokes: 0,
        };
        for (index, (_, zone)) in instrument.zones().iter().enumerate() {
            if !takes(zone) || !zone.matches(note.get(), velocity.get()) {
                continue;
            }
            // An instrument holds no more zones than there are places here.
            if let Some(place) = matched.zones.get_mut(matched.count) {
                *place = index;
                matched.count += 1;
                if let Some(group) = zone.choke_group() {
                    matched.chokes |= 1u16 << group.number();
                }
            }
        }
        matched
    }

    /// The zones, by where they are among the instrument's.
    fn zones(&self) -> impl Iterator<Item = usize> + Clone + '_ {
        self.zones.iter().take(self.count).copied()
    }
}

/// Which voices are sounding, each by its place in the pool, in no order.
struct Sounding {
    places: [u16; VOICES],
    count: usize,
}

impl Sounding {
    const NONE: Self = Self {
        places: [0; VOICES],
        count: 0,
    };

    /// Each voice listed, by its place in the pool.
    fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        let listed = self.places.iter().take(self.count);
        listed.map(|&place| usize::from(place))
    }

    /// The voice listed at `at`, when as many are listed.
    fn at(&self, at: usize) -> Option<usize> {
        let listed = self.places.get(at).filter(|_| at < self.count);
        listed.map(|&place| usize::from(place))
    }

    /// Lists the voice at `index` in the pool, once.
    fn add(&mut self, index: usize) {
        let Ok(place) = u16::try_from(index) else {
            return;
        };
        if self.iter().any(|listed| listed == index) {
            return;
        }
        if let Some(free) = self.places.get_mut(self.count) {
            *free = place;
            self.count += 1;
        }
    }

    /// Takes the voice listed at `at` off the list, the last listed taking its place.
    fn drop_at(&mut self, at: usize) {
        let Some(last) = self.count.checked_sub(1).filter(|&last| at <= last) else {
            return;
        };
        if let (Some(&moved), true) = (self.places.get(last), at < last) {
            if let Some(place) = self.places.get_mut(at) {
                *place = moved;
            }
        }
        self.count = last;
    }

    /// Keeps on the list each voice `keep` says is to stay. One that is not gives its
    /// place to the last listed, which `keep` is asked about next.
    fn retain(&mut self, mut keep: impl FnMut(usize) -> bool) {
        let mut at = 0;
        while let Some(index) = self.at(at) {
            if keep(index) {
                at += 1;
            } else {
                self.drop_at(at);
            }
        }
    }

    fn clear(&mut self) {
        self.count = 0;
    }
}

/// The last frames of voices taken or stopped while they sounded, fading out
/// together. Each is heard once more on the frame after its voice's last, and from
/// there goes down as a voice let go at once does, 60 dB in [`FAST_RELEASE_MS`],
/// whenever it was added and however many fade beside it: what already fades when
/// one more frame is added goes down on from where it is, together with it. Once
/// the fade is below the floor of silence it is over.
#[derive(Clone, Copy, Debug, Default)]
struct Fade {
    /// What fades, as it stood when its fade last began, and the fade since.
    going: Option<([f64; 2], HoldDecayEnv)>,
}

impl Fade {
    fn is_over(&self) -> bool {
        self.going.is_none()
    }

    /// Adds the last frame of one more voice, when it is heard. `begun` is a fade
    /// as it begins.
    fn add(&mut self, frame: [f32; 2], begun: HoldDecayEnv) {
        if !heard(frame) {
            return;
        }
        let now = |(from, down): ([f64; 2], HoldDecayEnv)| from.map(|side| side * down.level());
        let [left, right] = self.going.map_or([0.0; 2], now);
        let from = [left + f64::from(frame[0]), right + f64::from(frame[1])];
        self.going = Some((from, begun));
    }

    /// Adds what is left of it to `into`, and as one channel to `scope`.
    fn render(&mut self, into: &mut [[f32; 2]], mut scope: Option<&mut [f32]>) {
        let Some((from, down)) = self.going.as_mut() else {
            return;
        };
        for (at, frame) in into.iter_mut().enumerate() {
            let level = down.next_sample();
            let [left, right] = from.map(|side| (side * level) as f32);
            frame[0] += left;
            frame[1] += right;
            if let Some(shown) = scope.as_deref_mut().and_then(|scope| scope.get_mut(at)) {
                *shown += stereo_mid([left, right]);
            }
            if down.level() == 0.0 {
                self.going = None;
                return;
            }
        }
    }
}

/// The fades on one rack: of what the song plays on it, and of what is tried out on
/// it, which is heard on the preview while the rack is silenced.
#[derive(Clone, Copy, Debug)]
struct RackFades {
    rack: RackId,
    played: Fade,
    tried: Fade,
}

impl RackFades {
    fn is_over(&self) -> bool {
        self.played.is_over() && self.tried.is_over()
    }
}

/// Whether a frame is loud enough to fade out rather than let go.
fn heard(frame: [f32; 2]) -> bool {
    let floor = f32::of(TAIL_SILENCE_FLOOR);
    frame[0].abs() >= floor || frame[1].abs() >= floor
}

/// The pitch a zone played one note at a time last reached.
#[derive(Clone, Copy, Debug)]
struct MonoPitch {
    seat: Seat,
    pitch: f64,
}

/// The pitches the zones played one note at a time last reached, for the next note
/// of each to glide from.
struct MonoMemory {
    pitches: Box<[Option<MonoPitch>]>,
    /// Where the oldest is overwritten next when every place is taken.
    cursor: usize,
}

impl MonoMemory {
    fn new() -> Self {
        Self {
            pitches: vec![None; MONO_MEMORY].into_boxed_slice(),
            cursor: 0,
        }
    }

    fn clear(&mut self) {
        self.pitches.fill(None);
        self.cursor = 0;
    }

    /// Forgets the zones of the racks `gone` names.
    fn forget(&mut self, gone: impl Fn(RackId) -> bool) {
        for remembered in self.pitches.iter_mut() {
            if remembered.is_some_and(|mono| gone(mono.seat.rack)) {
                *remembered = None;
            }
        }
    }

    fn pitch(&self, seat: Seat) -> Option<f64> {
        let remembered = self.pitches.iter().flatten();
        remembered
            .filter(|mono| mono.seat == seat)
            .map(|mono| mono.pitch)
            .next()
    }

    /// Remembers the pitch a zone reached: over what was remembered of it, else in a
    /// free place, else over the oldest.
    fn remember(&mut self, seat: Seat, pitch: f64) {
        if !pitch.is_finite() {
            return;
        }
        let of_seat = |mono: &Option<MonoPitch>| mono.is_some_and(|mono| mono.seat == seat);
        let place = self.pitches.iter().position(of_seat);
        let place = place.or_else(|| self.pitches.iter().position(Option::is_none));
        let place = place.unwrap_or_else(|| {
            let oldest = self.cursor % MONO_MEMORY;
            self.cursor = self.cursor.wrapping_add(1);
            oldest
        });
        if let Some(remembered) = self.pitches.get_mut(place) {
            *remembered = Some(MonoPitch { seat, pitch });
        }
    }
}

/// The voices.
///
/// Made once, with everything on the heap; nothing it does afterwards allocates.
pub struct Pool {
    /// The rate every voice runs at, in hertz.
    rate: f64,
    voices: Box<[Voice]>,
    sounding: Sounding,
    /// Where the search for a silent voice starts.
    cursor: usize,
    /// What voices taken or stopped while they sounded leave fading, on each rack
    /// that has any, and on the preview.
    fades: [Option<RackFades>; MAX_RACKS],
    previewed: Fade,
    /// A fade as it begins.
    fade: HoldDecayEnv,
    keys: Box<[KeysDown]>,
    mono: MonoMemory,
    /// Whether the sound has been written anew since the voices last followed it.
    rewritten: bool,
    /// The sample the preview plays, when one is held.
    preview: Option<Arc<SampleData>>,
}

impl Pool {
    /// Voices that run at `sample_rate`, and at nothing else.
    pub fn new(sample_rate: f64) -> Self {
        let rate = sanitize_sample_rate(sample_rate);
        Self {
            rate,
            voices: (0..VOICES).map(|_| Voice::idle(rate)).collect(),
            sounding: Sounding::NONE,
            cursor: 0,
            fades: [None; MAX_RACKS],
            previewed: Fade::default(),
            fade: HoldDecayEnv::new(rate, 0.0, FAST_RELEASE_MS as f32),
            keys: vec![KeysDown::NONE; MAX_INSTRUMENTS].into_boxed_slice(),
            mono: MonoMemory::new(),
            rewritten: true,
            preview: None,
        }
    }

    /// Holds `sample` as what the preview plays, or nothing, and gives back what it
    /// held, to be let go of away from the audio thread. Every voice sounding
    /// something not in the song, which may read the sample it held, fades out.
    #[must_use = "what the preview held is let go of away from the audio thread"]
    pub fn hold_preview(&mut self, sample: Option<Arc<SampleData>>) -> Option<Arc<SampleData>> {
        self.stop_previews();
        std::mem::replace(&mut self.preview, sample)
    }

    /// The rate every voice runs at, in hertz.
    pub fn rate(&self) -> f64 {
        self.rate
    }

    /// How many frames a note held for `seconds` is held: at least one, and one for a
    /// length that is not a number.
    fn frames_in(&self, seconds: f64) -> u32 {
        let frames = (seconds * self.rate).round();
        sanitize_clamp(frames, 1.0, f64::from(u32::MAX), 1.0) as u32
    }

    /// The voices that are sounding, each by its place in the pool.
    fn each_sounding(&self) -> impl Iterator<Item = usize> + '_ {
        self.sounding.iter()
    }

    /// How many voices are sounding.
    pub fn sounding(&self) -> usize {
        self.each_sounding()
            .filter(|&index| self.voices.get(index).is_some_and(Voice::is_sounding))
            .count()
    }

    /// Stops every voice at once, and forgets every key held by hand and what zones
    /// last reached: a key that comes up afterwards hands its note to no other.
    pub fn clear(&mut self) {
        for voice in self.voices.iter_mut() {
            voice.stop();
        }
        self.sounding.clear();
        self.fades = [None; MAX_RACKS];
        self.previewed = Fade::default();
        self.mono.clear();
        self.keys.fill(KeysDown::NONE);
    }

    /// Stops every voice that sounds something not in the song, each fading out from
    /// its last frame as a voice taken does.
    fn stop_previews(&mut self) {
        let (voices, previewed, fade) = (&mut self.voices, &mut self.previewed, self.fade);
        self.sounding.retain(|index| {
            let Some(voice) = voices.get_mut(index) else {
                return true;
            };
            if voice.origin() != Some(Origin::Preview) {
                return true;
            }
            previewed.add(voice.last_output(), fade);
            voice.stop();
            false
        });
    }

    /// Stops whatever is being tried out, and nothing the score or a hand plays: what
    /// is not in the song stops, and a rack tried out rings out.
    pub fn stop_auditions(&mut self) {
        self.stop_previews();
        for index in self.sounding.iter() {
            let Some(voice) = self.voices.get_mut(index) else {
                continue;
            };
            if voice.origin().is_some_and(Origin::is_audition) {
                voice.stop_audition();
            }
        }
    }

    /// Whether anything tried out is sounding and has not been told to stop.
    pub fn is_auditioning(&self) -> bool {
        self.each_sounding()
            .any(|index| self.voices.get(index).is_some_and(Voice::is_auditioning))
    }

    /// Lets go of every note held by a key, and forgets the keys.
    pub fn release_keys(&mut self) {
        for index in self.sounding.iter() {
            let Some(voice) = self.voices.get_mut(index) else {
                continue;
            };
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
        for index in self.sounding.iter() {
            let Some(voice) = self.voices.get_mut(index) else {
                continue;
            };
            if voice.seat().is_some_and(|seat| gone(seat.rack)) {
                voice.stop();
            }
        }
        for keys in self.keys.iter_mut() {
            if keys.rack().is_some_and(gone) {
                *keys = KeysDown::NONE;
            }
        }
        self.mono.forget(gone);
        for fades in &mut self.fades {
            if fades.is_some_and(|fades| gone(fades.rack)) {
                *fades = None;
            }
        }
    }

    /// The fades of a rack of `sound`: where they already are, else in a free place,
    /// else in the place of a rack the sound no longer has. A rack the sound does not
    /// have has none, for it is heard nowhere.
    fn fades_of(&mut self, rack: RackId, sound: &Sound) -> Option<&mut RackFades> {
        sound.slot_of(rack)?;
        let fades = &self.fades;
        let place = fades
            .iter()
            .position(|held| held.is_some_and(|f| f.rack == rack));
        let free = || {
            fades
                .iter()
                .position(|held| held.is_none_or(|f| f.is_over()))
        };
        let stale = || {
            let gone = |held: &Option<RackFades>| {
                held.is_some_and(|fades| sound.slot_of(fades.rack).is_none())
            };
            fades.iter().position(gone)
        };
        let place = place.or_else(free).or_else(stale)?;
        let held = self.fades.get_mut(place)?;
        if held.is_none_or(|fades| fades.rack != rack) {
            *held = Some(RackFades {
                rack,
                played: Fade::default(),
                tried: Fade::default(),
            });
        }
        held.as_mut()
    }

    /// Fades out the last frame of a voice about to be taken, where it was heard.
    fn fade_out(&mut self, index: usize, sound: &Sound) {
        let Some(voice) = self.voices.get(index) else {
            return;
        };
        let (Some(origin), last) = (voice.origin(), voice.last_output()) else {
            return;
        };
        let begun = self.fade;
        let fade = match origin.seat() {
            None => Some(&mut self.previewed),
            Some(seat) => {
                let fades = self.fades_of(seat.rack, sound);
                let tried = origin.is_audition();
                fades.map(|fades| {
                    if tried {
                        &mut fades.tried
                    } else {
                        &mut fades.played
                    }
                })
            }
        };
        if let Some(fade) = fade {
            fade.add(last, begun);
        }
    }

    /// The voice a new note takes: a silent one; else the quietest of those in their
    /// release that sound something in the song; else the oldest that does; else the
    /// oldest. A voice taken while it sounds is faded out.
    fn take_voice(&mut self, sound: &Sound) -> usize {
        let silent = (0..VOICES)
            .map(|offset| (self.cursor + offset) % VOICES)
            .find(|&index| {
                self.voices
                    .get(index)
                    .is_some_and(|voice| !voice.is_sounding())
            });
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
        self.fade_out(index, sound);
        self.cursor = (index + 1) % VOICES;
        index
    }

    /// Where the keys held on a rack are kept: where they already are, else a free
    /// place, else the first.
    fn keys_of(&mut self, rack: RackId) -> usize {
        let held = self.keys.iter().position(|keys| keys.rack() == Some(rack));
        let free = || self.keys.iter().position(|keys| keys.rack().is_none());
        let index = held.or_else(free).unwrap_or(0);
        let elsewhere = self
            .keys
            .get_mut(index)
            .filter(|keys| keys.rack() != Some(rack));
        if let Some(keys) = elsewhere {
            *keys = KeysDown::on(rack);
        }
        index
    }

    /// Cuts short every voice on a rack whose choke group is among `groups`, but those
    /// whose seat is `spared`.
    fn choke(&mut self, rack: RackId, groups: u16, spared: impl Fn(Seat) -> bool) {
        for index in self.sounding.iter() {
            let Some(voice) = self.voices.get_mut(index) else {
                continue;
            };
            let on_rack = voice.seat().filter(|seat| seat.rack == rack);
            if on_rack.is_none_or(&spared) {
                continue;
            }
            let group = voice.choke_group().map_or(0, |group| group.number());
            if group > 0 && groups & (1u16 << group) != 0 {
                voice.choke();
            }
        }
    }

    /// The voice a zone played one note at a time is sounding, for its next note to
    /// take over: one not yet in its release before one that is. Any other voice of
    /// the zone is let go. With it, whether the next note carries the envelopes on:
    /// the zone plays legato, and the voice's note is still held.
    fn mono_voice(&mut self, seat: Seat, legato: bool) -> Option<(usize, bool)> {
        let of_zone = |voice: &Voice| voice.sounds(seat);
        let held = |voice: &Voice| of_zone(voice) && !voice.is_releasing();
        let first = |is: &dyn Fn(&Voice) -> bool| {
            let mut sounding = self.each_sounding();
            sounding.find(|&index| self.voices.get(index).is_some_and(is))
        };
        let taken = first(&held).or_else(|| first(&of_zone))?;
        for index in self.sounding.iter() {
            let Some(voice) = self.voices.get_mut(index) else {
                continue;
            };
            if index != taken && of_zone(voice) {
                voice.force_release();
            }
        }
        let voice = self.voices.get(taken)?;
        Some((taken, legato && !voice.is_releasing() && voice.is_held()))
    }

    /// Plays one zone of an instrument for a note: on the voice the zone is sounding,
    /// when the zone is played one note at a time, and otherwise on a new one.
    ///
    /// When `ramp` is `Some((end_lanes, remaining))` and the note starts on a fresh voice
    /// (`take_over.is_none()`), the voice snaps to its start position and immediately arms
    /// a `remaining`-frame straight ramp toward `end_lanes`.
    fn strike_zone(
        &mut self,
        now: &Now<'_>,
        layer: &Layer<'_, '_>,
        ramp: Option<(LanePos, NonZeroUsize)>,
    ) {
        let Layer {
            seat,
            slot,
            zone,
            note,
            position,
            given,
        } = *layer;
        let sound = now.sound();
        let gate_frames = match note.hold {
            Hold::Key(_) => None,
            Hold::For(seconds) => Some(self.frames_in(seconds)),
        };
        let voices = given.playing().voice();
        let mono = layer.is_mono();
        let glides = mono && voices.glide_ms() > 0.0;
        let start = VoiceStart {
            note: note.note,
            velocity: note.velocity,
            gate_frames,
            seed: note.seed,
            clock: now.frames,
            glide_from_pitch: glides.then(|| self.mono.pitch(seat)).flatten(),
        };
        let taken_over = mono.then(|| self.mono_voice(seat, voices.legato)).flatten();
        let (at, take_over) = match taken_over {
            Some((at, legato)) => (at, Some(legato)),
            None => (self.take_voice(sound), None),
        };

        let strike = Strike {
            origin: (note.origin)(seat),
            zone,
            samples: SampleSource::Rack {
                rack: seat.rack,
                zone: seat.zone,
            },
            given,
            key: note.hold.key(),
            start,
            bpm: now.bpm,
            take_over,
        };
        let moved = Moved {
            sound,
            bank: now.samples,
            slot,
            seat,
            position,
            locks: note.locks,
        };
        let Some(voice) = self.voices.get_mut(at) else {
            return;
        };
        let prev_locks = take_over.is_some().then(|| voice.held_locks());
        voice.strike(&strike, Some(&moved));
        if let Some((end_lanes, remaining)) = ramp {
            let has_lanes = sound.params().iter().any(|lane| lane.at.rack == slot);
            if has_lanes {
                if let Some(instrument) = sound.rack(slot).and_then(Rack::instrument) {
                    voice.follow(&Following {
                        sound,
                        slot,
                        instrument,
                        lanes: end_lanes.for_score(now.score),
                        pace: Pace::Ramp(remaining),
                        rewritten: false,
                        glide_over: prev_locks,
                    });
                }
            }
        }
        let reached = voice.target_pitch();
        if mono {
            self.mono.remember(seat, reached);
        }
        self.sounding.add(at);
    }

    /// Cuts short what the zones a note matched choke on the rack, and then plays each
    /// of those zones as one layer of the note: zones struck together do not choke one
    /// another, and a zone played one note at a time does not choke the voices it
    /// takes over. Cut short first, a voice of the group is in its release when a
    /// layer asks for a voice, and is taken before any voice still held.
    fn strike_layers<'r>(
        &mut self,
        now: &Now<'_>,
        rack: Playable<'_>,
        matched: &Matched,
        ramp: Option<(LanePos, NonZeroUsize)>,
        layer: impl Fn(usize, &Zone) -> Request<'r>,
    ) {
        let mut layers = [None; MAX_ZONES];
        let zones = matched.zones().enumerate();
        for ((at, index), prepared) in zones.zip(layers.iter_mut()) {
            *prepared = Layer::of(now, rack, index, |zone| layer(at, zone));
        }
        let layers = layers.iter().flatten();
        if matched.chokes != 0 {
            let mono = layers.clone().filter(|layer| layer.is_mono());
            let taken_over = |seat: Seat| mono.clone().any(|layer| layer.seat == seat);
            self.choke(rack.id, matched.chokes, taken_over);
        }
        for layer in layers {
            self.strike_zone(now, layer, ramp);
        }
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
        struck_again: impl Fn(usize) -> bool,
        serial: &mut u32,
    ) {
        let mut fall_back = [(0usize, key, Struck::NOT_AT_ALL); MAX_ZONES];
        let mut falling = 0usize;
        for index in self.sounding.iter() {
            let Some(voice) = self.voices.get_mut(index) else {
                continue;
            };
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
                    if struck_again(index) {
                        continue;
                    }
                    let other = |held: MidiNote, struck: Struck| {
                        held != key && zone.matches(held.get(), struck.get())
                    };
                    let last = self.keys.get(keys).and_then(|down| down.last(other));
                    let place = fall_back.get_mut(falling);
                    if let (Some((held, struck)), Some(place)) = (last, place) {
                        *place = (index, held, struck);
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
        for &(index, held, velocity) in fall_back.iter().take(falling) {
            *serial = serial.wrapping_add(1);
            let note = Request {
                origin: Origin::Live,
                hold: Hold::Key(held),
                note: held,
                velocity,
                seed: *serial,
                position: None,
                locks: &[],
            };
            if let Some(layer) = Layer::of(now, rack, index, |_| note) {
                self.strike_zone(now, &layer, None);
            }
        }
    }

    /// Plays a note on a rack: on every zone of its instrument that is heard and
    /// answers to it, choking what those zones choke.
    fn strike(
        &mut self,
        now: &Now<'_>,
        rack: Playable<'_>,
        note: &Request<'_>,
        ramp: Option<(LanePos, NonZeroUsize)>,
    ) {
        let heard = |zone: &Zone| rack.instrument.zone_audible(zone);
        let matched = Matched::by(rack.instrument, note.note, note.velocity, heard);
        if let Hold::Key(key) = note.hold {
            let keys = self.keys_of(rack.id);
            if let Some(down) = self.keys.get_mut(keys) {
                down.press(key, note.velocity);
            }
            let mut serial = note.seed;
            let struck_again = |index| matched.zones().any(|zone| zone == index);
            let rack = (rack.id, Some(rack));
            self.retire_key(now, rack, key, keys, struck_again, &mut serial);
        }
        self.strike_layers(now, rack, &matched, ramp, |layer, _| Request {
            seed: mix_seed(note.seed, layer as u32),
            ..*note
        });
    }

    /// Plays a note of the score, every tone of it.
    pub fn play(&mut self, now: &Now<'_>, played: &Played<'_>) {
        self.play_ramped(now, played, None);
    }

    /// Plays a note of the score, arming any fresh voice with an immediate ramp over the
    /// remaining frames of the active follow interval when `ramp` is `Some`.
    pub(crate) fn play_ramped(
        &mut self,
        now: &Now<'_>,
        played: &Played<'_>,
        ramp: Option<(LanePos, NonZeroUsize)>,
    ) {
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
                hold: Hold::For(step_seconds * f64::from(tone.gate.as_f32())),
                note: tone.pitch,
                velocity: Struck::new(tone.velocity.as_f32()),
                seed,
                position: Some(played.position),
                locks: played.locks,
            };
            self.strike(now, rack, &note, ramp);
        }
    }

    /// Puts a key down on a rack, struck as hard as `velocity`.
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
            hold: Hold::Key(key),
            note: key,
            velocity: Struck::new(velocity),
            seed,
            position: None,
            locks: &[],
        };
        self.strike(now, rack, &note, None);
    }

    /// Lets a key up on a rack. `serial` seeds the notes zones fall back to, and is
    /// moved on for each.
    pub fn key_up(&mut self, now: &Now<'_>, rack: RackId, key: MidiNote, serial: &mut u32) {
        let keys = self.keys_of(rack);
        if let Some(down) = self.keys.get_mut(keys) {
            down.lift(key);
        }
        let playable = Playable::of(now.sound(), rack);
        self.retire_key(now, (rack, playable), key, keys, |_| false, serial);
    }

    /// Whether any key is currently held down by hand on `rack`.
    pub fn has_held_keys(&self, rack: RackId) -> bool {
        self.keys
            .iter()
            .any(|keys| keys.rack() == Some(rack) && !keys.is_empty())
    }

    /// Plays a note on a rack by hand, with no key to hold it, held for `seconds`.
    pub fn hit(
        &mut self,
        now: &Now<'_>,
        rack: RackId,
        note: MidiNote,
        velocity: f32,
        seed: u32,
        seconds: f64,
    ) {
        let Some(rack) = Playable::of(now.sound(), rack) else {
            return;
        };
        let note = Request {
            origin: Origin::Live,
            hold: Hold::For(seconds),
            note,
            velocity: Struck::new(velocity),
            seed,
            position: None,
            locks: &[],
        };
        self.strike(now, rack, &note, None);
    }

    /// Tries a rack of the song out, in place of whatever was being tried out. Every
    /// zone that answers plays, silenced or not, held for `seconds`.
    pub fn audition(
        &mut self,
        now: &Now<'_>,
        rack: RackId,
        note: MidiNote,
        velocity: f32,
        seed: u32,
        seconds: f64,
    ) {
        self.stop_auditions();
        let Some(rack) = Playable::of(now.sound(), rack) else {
            return;
        };
        let velocity = Struck::new(velocity);
        let matched = Matched::by(rack.instrument, note, velocity, |_| true);
        self.strike_layers(now, rack, &matched, None, |layer, _| Request {
            origin: Origin::Audition,
            hold: Hold::For(seconds),
            note,
            velocity,
            seed: mix_seed(seed, layer as u32),
            position: None,
            locks: &[],
        });
    }

    /// Strikes a zone that is not in the song on a voice of the preview.
    fn preview(&mut self, now: &Now<'_>, zone: &Zone, common: Common, start: VoiceStart) {
        let at = self.take_voice(now.sound());
        let strike = Strike {
            origin: Origin::Preview,
            zone,
            samples: SampleSource::Preview,
            given: Given::written(common, zone),
            key: None,
            start,
            bpm: now.bpm,
            take_over: None,
        };
        if let Some(voice) = self.voices.get_mut(at) {
            voice.strike(&strike, None);
            self.sounding.add(at);
        }
    }

    /// Tries out a sample by itself, in place of whatever was being tried out: `zone`
    /// plays the sample the preview holds, on its own root, until the sample ends.
    pub fn audition_sample(&mut self, now: &Now<'_>, zone: &Zone, velocity: f32, seed: u32) {
        self.stop_auditions();
        let start = VoiceStart {
            note: MidiNote::nearest(i32::from(zone.playing().root_midi())),
            velocity: Struck::new(velocity),
            gate_frames: None,
            seed,
            clock: now.frames,
            glide_from_pitch: None,
        };
        self.preview(now, zone, Common::default(), start);
    }

    /// Tries out an instrument that is not in the song, in place of whatever was
    /// being tried out, held for `seconds`. Every zone that answers plays, and when
    /// none does the first zone plays its own root.
    pub fn audition_instrument(
        &mut self,
        now: &Now<'_>,
        instrument: &Instrument,
        note: MidiNote,
        velocity: f32,
        seed: u32,
        seconds: f64,
    ) {
        self.stop_auditions();
        let velocity = Struck::new(velocity);
        let matched = Matched::by(instrument, note, velocity, |_| true);
        let answered = matched.count > 0;
        let first = (!answered).then_some(0);
        for (layer, index) in matched.zones().chain(first).enumerate() {
            let Some((_, zone)) = instrument.zones().get(index) else {
                continue;
            };
            let gate_frames = self.frames_in(seconds);
            let root = MidiNote::nearest(i32::from(zone.playing().root_midi()));
            let start = VoiceStart {
                note: if answered { note } else { root },
                velocity,
                gate_frames: Some(gate_frames),
                seed: mix_seed(seed, layer as u32),
                clock: now.frames,
                glide_from_pitch: None,
            };
            self.preview(now, zone, instrument.common(), start);
        }
    }

    /// Has the sounding voices follow the sound: the tempo; what is written to their
    /// instruments and zones, when the sound has been written anew
    /// ([`Self::rewritten`]); and what the lanes on their racks have moved to at
    /// `position` on the transport, in steps, gliding over [`cadence_dsp::smooth::GLIDE_MS`].
    pub fn follow(&mut self, score: &Score, position: f64, bpm: Bpm) {
        self.follow_at(score, LanePos::At(position), Pace::Glide, bpm);
    }

    /// Has the sounding voices follow the sound at `lanes` (evaluated within a step)
    /// using `pace` for lane-driven parameters and [`Pace::Glide`] for written edits.
    pub(crate) fn follow_within_step(
        &mut self,
        score: &Score,
        lanes: LanePos,
        pace: Pace,
        bpm: Bpm,
    ) {
        self.follow_at(score, lanes, pace, bpm);
    }

    fn follow_at(&mut self, score: &Score, lanes: LanePos, pace: Pace, bpm: Bpm) {
        let rewritten = std::mem::take(&mut self.rewritten);
        let sound = score.sound();
        let lanes = lanes.for_score(score);
        for index in self.sounding.iter() {
            let Some(voice) = self.voices.get_mut(index) else {
                continue;
            };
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
                    lanes,
                    pace,
                    rewritten,
                    glide_over: None,
                });
            }
        }
    }

    /// Renders up to [`AUDIO_SUB_BLOCK_FRAMES`] frames of every sounding voice into
    /// `out`, rack by rack, with what voices taken while they sounded leave fading.
    ///
    /// Something tried out on a rack whose instrument the sound says is not heard
    /// goes to the preview instead, and is still shown on the rack's scope. `watch`
    /// names a zone whose voices tell what each module and cable carried.
    pub fn render(
        &mut self,
        sound: &Sound,
        bank: &SampleBank,
        frames: usize,
        out: &mut Block,
        mut watch: Option<Watch<'_>>,
    ) {
        let frames = frames.min(AUDIO_SUB_BLOCK_FRAMES);
        out.clear();
        if frames == 0 {
            return;
        }
        let samples = Samples {
            bank,
            preview: self.preview.as_deref(),
        };

        let (voices, mono) = (&mut self.voices, &mut self.mono);
        self.sounding.retain(|index| {
            let Some(voice) = voices.get_mut(index) else {
                return false;
            };
            let Some(origin) = voice.origin() else {
                return false;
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
                return true;
            }
            // A zone played one note at a time glides its next note from where this
            // one ended.
            if let (Some(seat), true) = (origin.seat(), voice.is_mono()) {
                mono.remember(seat, voice.pitch());
            }
            false
        });

        for held in &mut self.fades {
            let Some(fades) = held.as_mut() else {
                continue;
            };
            // A rack the sound no longer has can be heard nowhere.
            let Some(slot) = sound.slot_of(fades.rack) else {
                *held = None;
                continue;
            };
            let cued = !sound.heard().plays(fades.rack);
            for (fade, cued) in [(&mut fades.played, false), (&mut fades.tried, cued)] {
                if !fade.is_over() {
                    let (into, scope) = out.rack(slot, cued, frames);
                    fade.render(into, scope);
                }
            }
            if fades.is_over() {
                *held = None;
            }
        }
        if !self.previewed.is_over() {
            self.previewed.render(out.preview(frames), None);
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
        key, listen, ms, now, rack, record, record_both, slot, song, sound, zone_gone_after, HELD,
        KIT, LEAD, RATE,
    };
    use cadence_dsp::sampler_voice::SampleLoopMode;
    use cadence_playback::score::Score;
    use cadence_sound::instrument::{
        InPort, KeyRange, ModuleKind, OutModule, SamplerParams, VelocityRange, ZoneParam,
    };
    use cadence_sound::mixer::Rack;
    use cadence_sound::sample::ModuleSampleKey;

    /// Renders one frame and gives a rack's sound and its scope.
    type OneFrame<'a> = dyn FnMut(&mut Pool, &Score, RackId) -> ([f32; 2], f32) + 'a;

    /// Two synths that answer to every key, each note gone 20 ms after it is let go.
    fn two_synths() -> Score {
        let synth = || Instrument::of(zone_gone_after(20.0));
        let racks = vec![rack(LEAD, "Lead", synth()), rack(KIT, "Other", synth())];
        song(sound(racks, 4)).finish().unwrap()
    }

    /// Whether a key of the lead holds a note: once whatever was already ending has
    /// ended, letting the key up ends a note, and one voice fewer sounds.
    fn holds(pool: &mut Pool, score: &Score, note: u8) -> bool {
        let bank = SampleBank::default();
        listen(pool, score, ms(30.0));
        let sounding = pool.sounding();
        pool.key_up(&now(score, &bank), LEAD, key(note), &mut 0);
        listen(pool, score, ms(30.0));
        pool.sounding() < sounding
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
    fn with_every_voice_held_a_new_note_takes_the_oldest() {
        let (score, bank) = (two_synths(), SampleBank::default());
        let mut pool = full_but(&score, &bank, 0);
        pool.hit(&now(&score, &bank), KIT, key(60), 1.0, 999, HELD);
        assert_eq!(pool.sounding(), VOICES);
        assert!(!holds(&mut pool, &score, 0));
        assert!(holds(&mut pool, &score, 1));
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
        let mut block = Block::new();
        // One frame of a rack: its sound and its scope.
        let mut frame = |pool: &mut Pool, score: &Score, rack: RackId| {
            pool.render(score.sound(), &bank, 1, &mut block, None);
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
                pool.hit(&now(&score, &bank), KIT, key(60), 1.0, note as u32, HELD);
            }
            last
        };

        let mut pool = Pool::new(RATE);
        let (before, scope) = taken(&mut pool, &mut frame);
        assert!(before[0] > 0.2 && before[0] > before[1] * 2.0, "{before:?}");
        assert!((scope - stereo_mid(before)).abs() < 1e-6);

        // From the frame the voice was taken on, down ever more slowly, the scope
        // showing what the rack sounds: 60 dB down in ten milliseconds, as a voice let
        // go at once is, and then nothing at all.
        let mut fading = Vec::new();
        loop {
            let (sound, scope) = frame(&mut pool, &score, LEAD);
            if sound == [0.0; 2] {
                assert_eq!(scope, 0.0);
                break;
            }
            assert!((scope - stereo_mid(sound)).abs() < 1e-6);
            fading.push(sound);
            assert!(fading.len() < ms(30.0), "{sound:?} after 30 ms");
        }
        assert_eq!(fading[0], before);
        let steps: Vec<f32> = fading.windows(2).map(|two| two[0][0] - two[1][0]).collect();
        assert!(steps.windows(2).all(|two| two[0] > 0.0 && two[1] < two[0]));
        let at_ten = fading[ms(10.0)];
        assert!((at_ten[0] / before[0] - 1e-3).abs() < 1e-5, "{at_ten:?}");
        assert!((at_ten[1] / before[1] - 1e-3).abs() < 1e-5, "{at_ten:?}");

        // The racks change places while a fade runs: it stays with its rack.
        pool.clear();
        taken(&mut pool, &mut frame);
        let [lead, other] = racks();
        let turned = song_of(vec![other.clone(), lead]);
        pool.rewritten(turned.sound());
        let (sound, scope) = frame(&mut pool, &turned, LEAD);
        assert!(scope > 0.0 && (scope - stereo_mid(sound)).abs() < 1e-6);

        // The rack is taken out: the fade goes with it when the pool is told, and when
        // it is rendered into a sound without the rack untold. Either way, it is not
        // heard when the rack comes back.
        let alone = song_of(vec![other]);
        pool.rewritten(alone.sound());
        pool.rewritten(score.sound());
        assert_eq!(frame(&mut pool, &score, LEAD), ([0.0; 2], 0.0));
        pool.clear();
        taken(&mut pool, &mut frame);
        assert_eq!(frame(&mut pool, &alone, KIT), ([0.0; 2], 0.0));
        assert_eq!(frame(&mut pool, &score, LEAD), ([0.0; 2], 0.0));
    }

    #[test]
    fn a_voice_in_its_release_is_taken_before_one_that_is_held() {
        let (score, bank) = (two_synths(), SampleBank::default());
        let mut pool = full_but(&score, &bank, 0);
        let mut serial = 0;
        pool.key_up(&now(&score, &bank), KIT, key(50), &mut serial);
        listen(&mut pool, &score, 64);

        pool.hit(&now(&score, &bank), KIT, key(60), 1.0, 999, HELD);
        assert_eq!(pool.sounding(), VOICES);
        assert!(holds(&mut pool, &score, 0));
    }

    #[test]
    fn what_is_tried_out_apart_from_the_song_is_the_last_to_be_taken() {
        let (score, bank) = (two_synths(), SampleBank::default());
        let mut pool = Pool::new(RATE);
        // The oldest voice of all is the preview's.
        pool.audition_sample(&now(&score, &bank), &default_synth_zone(), 1.0, 1);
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
        pool.hit(&now(&score, &bank), KIT, key(127), 1.0, 999, HELD);
        assert!(pool.is_auditioning());
        assert!(!holds(&mut pool, &score, 0));
    }

    #[test]
    fn a_silent_voice_is_taken_before_any_that_sounds() {
        let (score, bank) = (two_synths(), SampleBank::default());
        let mut pool = full_but(&score, &bank, 1);
        pool.hit(&now(&score, &bank), LEAD, key(60), 1.0, 999, HELD);
        assert_eq!(pool.sounding(), VOICES);
        assert!(holds(&mut pool, &score, 0));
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
        // The soft layer is heard on the left alone, the hard one on the right.
        let (soft, hard) = (ZoneId::FIRST, cadence_id::id!(ZoneId(2)));
        let layers = |keys: KeyRange| {
            let mut soft_zone = layer(0.0, 0.5);
            soft_zone.set_keys(keys);
            soft_zone.set_param(ZoneParam::Pan, -1.0).unwrap();
            let mut hard_zone = layer(0.5, 1.0);
            hard_zone.set_param(ZoneParam::Pan, 1.0).unwrap();
            let zones = vec![(soft, soft_zone), (hard, hard_zone)];
            let lead = rack(LEAD, "Lead", Instrument::new(None, zones).unwrap());
            song(sound(vec![lead], 4)).finish().unwrap()
        };
        let score = layers(KeyRange::ALL);
        let bank = SampleBank::default();
        let at = now(&score, &bank);
        // How many cycles each side plays in 100 ms, once whatever was let go has
        // gone: 26 for key 60 and 29 for key 62; none when a side is silent.
        let held = |pool: &mut Pool, score: &Score| {
            listen(pool, score, ms(40.0));
            let heard = record_both(pool, score, &bank, ms(100.0), LEAD);
            [0, 1].map(|side| {
                let loudest = heard
                    .iter()
                    .map(|frame| frame[side].abs())
                    .fold(0.0, f64::max);
                let rising = heard
                    .windows(2)
                    .filter(|w| w[0][side] < 0.0 && w[1][side] >= 0.0);
                (loudest > 1e-3).then(|| rising.count())
            })
        };
        let key_of = |cycles: Option<usize>| match cycles {
            Some(25..=27) => Some(60),
            Some(28..=30) => Some(62),
            Some(other) => panic!("{other} cycles"),
            None => None,
        };
        let keys = |pool: &mut Pool, score: &Score| held(pool, score).map(key_of);
        let loudest = |pool: &mut Pool| {
            let heard = record_both(pool, &score, &bank, ms(10.0), LEAD);
            heard.iter().map(|frame| frame[0].abs()).fold(0.0, f64::max)
        };
        let mut pool = Pool::new(RATE);

        // A key is given to the layer the velocity it was struck at falls in.
        pool.key_down(&at, LEAD, key(60), 0.4, 1);
        assert_eq!(keys(&mut pool, &score), [Some(60), None]);

        // Struck again in the same layer, its envelopes carry on from where they are,
        // on the one voice.
        let before = loudest(&mut pool);
        pool.key_down(&at, LEAD, key(60), 0.4, 2);
        let after = loudest(&mut pool);
        assert!((after / before - 1.0).abs() < 0.02, "{before} then {after}");
        assert_eq!(pool.sounding(), 1);

        // Struck harder, it moves to the hard layer.
        pool.key_down(&at, LEAD, key(60), 0.9, 3);
        assert_eq!(keys(&mut pool, &score), [None, Some(60)]);
        let mut serial = 3;
        pool.key_up(&at, LEAD, key(60), &mut serial);
        assert_eq!(keys(&mut pool, &score), [None, None]);

        pool.key_down(&at, LEAD, key(62), 0.45, 4);
        pool.key_down(&at, LEAD, key(60), 0.4, 5);
        assert_eq!(keys(&mut pool, &score), [Some(60), None]);
        // The key moves to the hard layer, and the soft one falls back to the key it
        // still holds.
        pool.key_down(&at, LEAD, key(60), 0.9, 6);
        assert_eq!(keys(&mut pool, &score), [Some(62), Some(60)]);
        let mut serial = 7;
        pool.key_up(&at, LEAD, key(60), &mut serial);
        assert_eq!(keys(&mut pool, &score), [Some(62), None]);

        // The soft layer is written to stop below the key it holds: struck again, the
        // key is let go and nothing answers.
        let narrowed = layers(KeyRange::new(0, 61).unwrap());
        pool.rewritten(narrowed.sound());
        pool.key_down(&now(&narrowed, &bank), LEAD, key(62), 0.4, 8);
        assert_eq!(keys(&mut pool, &narrowed), [None, None]);
    }

    #[test]
    fn a_zone_played_one_note_at_a_time_glides_from_where_its_last_note_ended() {
        let mut gliding = zone_gone_after(20.0);
        let voice = gliding.playing().voice().with_voice_mode(VoiceMode::Mono);
        gliding.set_voice(voice.with_glide_ms(200.0).unwrap());
        let racks = vec![rack(LEAD, "Lead", Instrument::of(gliding))];
        let score = song(sound(racks, 4)).finish().unwrap();
        let bank = SampleBank::default();
        // How many cycles the lead goes through in the first 50 ms of what it plays.
        let cycles = |pool: &mut Pool| {
            let heard = record(pool, &score, &bank, 2_400, LEAD);
            heard
                .windows(2)
                .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
                .count()
        };
        let hit = |pool: &mut Pool, note: u8| {
            pool.hit(&now(&score, &bank), LEAD, key(note), 1.0, 1, HELD);
        };
        let from_rest = |note: u8| {
            let mut pool = Pool::new(RATE);
            hit(&mut pool, note);
            cycles(&mut pool)
        };
        let (low, high) = (from_rest(48), from_rest(60));
        assert!(high >= low + 5, "{low} and {high}");
        let near = |heard: usize, of: usize| heard.abs_diff(of) <= 1;

        // The first note has nowhere to glide from.
        let mut pool = Pool::new(RATE);
        hit(&mut pool, 48);
        assert!(near(cycles(&mut pool), low));
        listen(&mut pool, &score, 48_000);
        assert_eq!(pool.sounding(), 0);

        // The next note starts from the pitch the last one ended on, on a voice from
        // rest.
        hit(&mut pool, 60);
        let glided = cycles(&mut pool);
        assert!(
            glided > low + 1 && glided + 1 < high,
            "{low}, {glided}, {high}"
        );
        listen(&mut pool, &score, 48_000);

        // Cleared, the voices remember no pitch, and a note starts on its own.
        hit(&mut pool, 48);
        listen(&mut pool, &score, 48_000);
        pool.clear();
        hit(&mut pool, 60);
        assert!(near(cycles(&mut pool), high));
        listen(&mut pool, &score, 48_000);

        // A sound without the rack forgets it.
        hit(&mut pool, 48);
        listen(&mut pool, &score, 48_000);
        let other = vec![rack(KIT, "Other", Instrument::of(zone_gone_after(20.0)))];
        let other = song(sound(other, 4)).finish().unwrap();
        pool.rewritten(other.sound());
        pool.rewritten(score.sound());
        hit(&mut pool, 60);
        assert!(near(cycles(&mut pool), high));
    }
}
