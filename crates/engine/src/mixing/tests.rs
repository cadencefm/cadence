use super::{Mixing, Playhead};
use crate::voices::fixture::{short_zone, song, BPM, RATE};
use crate::voices::Block;
use cadence_dsp::delay::{DelayMode, DelayPatch};
use cadence_dsp::dynamics::{limiter_lookahead_frames, CompressorPatch, LimiterPatch};
use cadence_dsp::env::{CompiledFilterPattern, MAX_FILTER_ENV_STEPS};
use cadence_dsp::filter::FilterPatch;
use cadence_dsp::rate::AUDIO_SUB_BLOCK_FRAMES;
use cadence_dsp::saturate::DrivePatch;
use cadence_dsp::tempo::Bpm;
use cadence_id::{id, EffectId, LaneId, LinkId, ModulatorId, NodeId, RackId};
use cadence_music::curve::ValueMode;
use cadence_playback::moving::Moving;
use cadence_playback::score::Score;
use cadence_playback::sound::{MixerTarget, Sound};
use cadence_sound::filter_grooves::GrooveSlot;
use cadence_sound::instrument::{EnvModule, Instrument, LfoModule};
use cadence_sound::mixer::{
    Duck, EffectDevice, EffectKind, EffectParam, FilterEffect, LiveFlags, Mixer, MixerName,
    MixerParam, ModKind, ModLink, ModTarget, Modulator, Rack, RackSend, Strip, StripParam,
    StripRef,
};
use cadence_testkit::heap_probe::assert_no_heap_operations;
use std::num::NonZeroUsize;
use std::ops::Range;
use std::sync::Arc;

const LEAD: RackId = id!(RackId(1));
const PAD: RackId = id!(RackId(2));
/// A rack with no instrument, which others play into.
const ROOM: RackId = id!(RackId(3));
const KICKS: LaneId = id!(LaneId(1));
const HATS: LaneId = id!(LaneId(2));
const MASTER: StripRef = StripRef::Master;

/// How long a note struck in a test is held.
const HELD_MS: f64 = 200.0;
/// How near a level is to another to count as the same.
const NEAR: f32 = 1e-5;

fn named(name: &str) -> MixerName {
    MixerName::new(name).expect("a short name")
}

/// A strip at a level and a pan, with these effects.
fn strip(gain: f32, pan: f32, chain: Vec<EffectDevice>) -> Strip {
    Strip::new(named("Strip"), chain, Vec::new(), Vec::new(), gain, pan).expect("a strip")
}

/// A strip at full level with one modulator moving something of it by `amount`.
fn moved_strip(kind: ModKind, lane: Option<LaneId>, target: ModTarget, amount: f32) -> Strip {
    let by = id!(ModulatorId(1));
    let modulator = Modulator::new(by, named("Mod"), kind, false, lane).expect("a modulator");
    let link = ModLink::new(id!(LinkId(1)), by, target, amount).expect("a link");
    Strip::new(
        named("Strip"),
        Vec::new(),
        vec![modulator],
        vec![link],
        1.0,
        0.0,
    )
    .expect("a strip")
}

const FIRST: EffectId = id!(EffectId(1));

fn effect(kind: EffectKind) -> EffectDevice {
    EffectDevice::new(FIRST, named("Effect"), false, kind).expect("settings of the kind")
}

fn bypassed(kind: EffectKind) -> EffectDevice {
    EffectDevice::new(FIRST, named("Effect"), true, kind).expect("settings of the kind")
}

/// A limiter that leaves what is quieter than full level as it is, and gives it out
/// late by as far as it looks ahead.
fn limiter() -> EffectDevice {
    effect(EffectKind::Limiter(LimiterPatch::default()))
}

/// How far a limiter looks ahead, in frames.
fn ahead() -> usize {
    limiter_lookahead_frames(RATE)
}

/// A delay that gives nothing but one echo, a step after the sound.
fn echo(mix: f32) -> EffectDevice {
    effect(EffectKind::Delay(DelayPatch {
        mode: DelayMode::Stereo,
        steps: 1.0,
        feedback: 0.0,
        mix,
        ..DelayPatch::default()
    }))
}

/// How many frames a step lasts at the tempo of the tests.
fn step_frames() -> usize {
    (BPM.step_seconds() * RATE).round() as usize
}

/// An envelope that opens within a millisecond and stays open while its note is held.
fn opening() -> ModKind {
    ModKind::Env(EnvModule {
        attack_ms: 1.0,
        sustain: 1.0,
        release_ms: 20.0,
        ..EnvModule::default()
    })
}

/// A rack that plays, into `output`, with these sends.
fn playing(id: RackId, strip: Strip, output: StripRef, sends: &[(RackId, f32)]) -> Rack {
    let instrument = Some(Instrument::of(short_zone()));
    Rack::new(id, strip, instrument, output, sent(sends)).expect("a rack")
}

/// A rack others play into.
fn bus(id: RackId, strip: Strip, output: StripRef, sends: &[(RackId, f32)]) -> Rack {
    Rack::new(id, strip, None, output, sent(sends)).expect("a rack")
}

fn sent(sends: &[(RackId, f32)]) -> Vec<RackSend> {
    let send = |&(target, amount)| RackSend::new(target, amount).expect("a send");
    sends.iter().map(send).collect()
}

fn unity() -> Strip {
    strip(1.0, 0.0, Vec::new())
}

/// A mixer whose master is at full level.
fn mixer(racks: Vec<Rack>) -> Mixer {
    Mixer::new(unity(), racks, Vec::new()).expect("racks a mixer takes")
}

fn muted(strips: &[StripRef]) -> LiveFlags {
    let mut flags = LiveFlags::default();
    for &strip in strips {
        flags.set_strip_muted(strip, true);
    }
    flags
}

fn soloed(racks: &[RackId]) -> LiveFlags {
    let mut flags = LiveFlags::default();
    for &rack in racks {
        flags.set_rack_solo(rack, true);
    }
    flags
}

/// Something of the mixer held at one place along its dial for each step.
fn lane(target: impl Into<MixerTarget>, along: &[f32]) -> (MixerTarget, Moving) {
    let moving = Moving::new(ValueMode::Hold, along.iter().copied()).expect("steps");
    (target.into(), moving)
}

/// A mixer being mixed, and what its racks' voices play into it.
struct Desk {
    score: Score,
    mixing: Mixing,
    voices: Box<Block>,
    /// Where the transport is, in steps.
    position: f64,
    bpm: Bpm,
}

impl Desk {
    fn of(mixer: Mixer) -> Self {
        Self::with(mixer, LiveFlags::default(), 1, Vec::new())
    }

    fn flagged(mixer: Mixer, flags: LiveFlags) -> Self {
        Self::with(mixer, flags, 1, Vec::new())
    }

    /// A mixer under flags, in a song of so many steps with these lanes.
    fn with(
        mixer: Mixer,
        flags: LiveFlags,
        steps: usize,
        lanes: Vec<(MixerTarget, Moving)>,
    ) -> Self {
        let sound = Sound::new(mixer, flags, Arc::from([]), steps, Err);
        let mut sound = sound.expect("nothing followed");
        for (target, moving) in lanes {
            sound
                .drive_mixer(target, moving)
                .expect("a lane the sound takes");
        }
        Self::over(sound)
    }

    /// A sound being mixed.
    fn over(sound: Sound) -> Self {
        let score = song(sound).finish().expect("a score");
        Self {
            mixing: Mixing::new(score.sound(), RATE),
            score,
            voices: Block::new(),
            position: 0.0,
            bpm: BPM,
        }
    }

    /// Mixes runs until `out` is full, each as long as the mixing can mix at once.
    /// Before each, `play` has the voices play what they do over the frames of `out`
    /// the run is.
    fn fill(&mut self, out: &mut [[f32; 2]], play: impl Fn(&mut Block, &Score, Range<usize>)) {
        let mut from = 0;
        while from < out.len() {
            let left = NonZeroUsize::new(out.len() - from).expect("frames left");
            let run = self.mixing.run().at_most(left);
            let frames = from..from + run.frames().get();
            self.voices.clear();
            play(&mut self.voices, &self.score, frames.clone());
            let mut mixed = [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES];
            let at = self.at();
            self.mixing
                .render(&self.score, at, run, &self.voices, &mut mixed);
            out[frames.clone()].copy_from_slice(&mixed[..frames.len()]);
            from = frames.end;
        }
    }

    /// Mixes one block in which each of these racks' voices play one level
    /// throughout.
    fn block(&mut self, played: &[(RackId, [f32; 2])]) -> [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES] {
        let mut heard = [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES];
        self.fill(&mut heard, levels(played));
        heard
    }

    /// Mixes one block of what these racks' voices play.
    fn block_of(
        &mut self,
        played: &[(RackId, [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES])],
    ) -> [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES] {
        let mut heard = [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES];
        self.fill(&mut heard, |voices, score, frames| {
            for (rack, sound) in played {
                let into = playing_on(voices, score, *rack, frames.len());
                into.copy_from_slice(&sound[frames.clone()]);
            }
        });
        heard
    }

    /// Where the transport is, with the lanes read there.
    fn at(&self) -> Playhead {
        Playhead::reading(self.position, self.bpm)
    }

    /// Mixes the next run of whatever the voices hold.
    fn mix(&mut self) -> [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES] {
        let mut out = [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES];
        let (at, run) = (self.at(), self.mixing.run());
        self.mixing
            .render(&self.score, at, run, &self.voices, &mut out);
        out
    }

    /// What is heard at the end of a block in which these racks' voices play one
    /// level each.
    fn hear(&mut self, played: &[(RackId, [f32; 2])]) -> [f32; 2] {
        self.block(played)[AUDIO_SUB_BLOCK_FRAMES - 1]
    }

    /// What is heard after these racks' voices have played one level each for so
    /// many milliseconds.
    fn hear_after(&mut self, ms: f64, played: &[(RackId, [f32; 2])]) -> [f32; 2] {
        let blocks = (ms * 0.001 * RATE / AUDIO_SUB_BLOCK_FRAMES as f64).ceil() as usize;
        let mut heard = [0.0; 2];
        for _ in 0..blocks.max(1) {
            heard = self.hear(played);
        }
        heard
    }

    /// Everything heard over so many frames, in which these racks' voices play the
    /// one block they are given and then nothing.
    fn record(
        &mut self,
        frames: usize,
        played: &[(RackId, [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES])],
    ) -> Vec<[f32; 2]> {
        let mut heard = Vec::with_capacity(frames + AUDIO_SUB_BLOCK_FRAMES);
        heard.extend(self.block_of(played));
        while heard.len() < frames {
            heard.extend(self.block_of(&[]));
        }
        heard
    }

    /// Everything heard over so many frames in which these racks' voices play one
    /// level each.
    fn record_level(&mut self, frames: usize, played: &[(RackId, [f32; 2])]) -> Vec<[f32; 2]> {
        let mut heard = vec![[0.0; 2]; frames];
        self.fill(&mut heard, levels(played));
        heard
    }

    /// A note struck on a rack.
    fn strike(&mut self, rack: RackId, lane: Option<LaneId>) {
        self.strike_held(rack, lane, HELD_MS);
    }

    /// A note struck on a rack and held for so many milliseconds.
    fn strike_held(&mut self, rack: RackId, lane: Option<LaneId>, held_ms: f64) {
        let slot = self
            .score
            .sound()
            .slot_of(rack)
            .expect("a rack of the sound");
        let gate = (held_ms * 0.001 * RATE) as u32;
        self.mixing.struck(slot, lane, Some(gate));
    }
}

/// Where a rack's voices play over so many frames of a run.
fn playing_on<'a>(
    voices: &'a mut Block,
    score: &Score,
    rack: RackId,
    frames: usize,
) -> &'a mut [[f32; 2]] {
    let slot = score.sound().slot_of(rack).expect("a rack of the sound");
    voices.rack(slot, false, frames).0
}

/// Has each of these racks' voices play one level throughout.
fn levels(played: &[(RackId, [f32; 2])]) -> impl Fn(&mut Block, &Score, Range<usize>) + '_ {
    move |voices, score, frames| {
        for &(rack, level) in played {
            playing_on(voices, score, rack, frames.len()).fill(level);
        }
    }
}

#[track_caller]
fn assert_heard(heard: [f32; 2], expected: [f32; 2]) {
    let near = |a: f32, b: f32| (a - b).abs() <= NEAR;
    assert!(
        near(heard[0], expected[0]) && near(heard[1], expected[1]),
        "heard {heard:?}, expected {expected:?}"
    );
}

/// A level that has glided all but the whole way down.
#[track_caller]
fn assert_closed(heard: [f32; 2]) {
    assert!(
        heard[0].abs() < 1e-3 && heard[1].abs() < 1e-3,
        "heard {heard:?}"
    );
}

/// One frame of full level and then silence.
fn click() -> [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES] {
    let mut frames = [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES];
    frames[0] = [0.5, 0.5];
    frames
}

/// The frame of the loudest sound in what was heard.
fn loudest(heard: &[[f32; 2]]) -> usize {
    let level = |frame: &[f32; 2]| frame[0].abs().max(frame[1].abs());
    let mut at = 0;
    for (frame, sound) in heard.iter().enumerate() {
        if level(sound) > level(&heard[at]) {
            at = frame;
        }
    }
    at
}

#[test]
fn what_a_rack_plays_is_heard_at_the_level_of_its_fader_and_the_masters() {
    let lead = playing(LEAD, strip(0.5, 0.0, Vec::new()), MASTER, &[]);
    let racks = Mixer::new(strip(0.5, 0.0, Vec::new()), vec![lead], Vec::new());
    let mut desk = Desk::of(racks.expect("a mixer"));

    assert_heard(desk.hear(&[(LEAD, [0.8, 0.4])]), [0.2, 0.1]);
    assert_heard(desk.hear(&[]), [0.0, 0.0]);
}

#[test]
fn a_pan_to_one_side_leaves_that_side_whole_and_silences_the_other() {
    let left = playing(LEAD, strip(1.0, -1.0, Vec::new()), MASTER, &[]);
    let right = playing(PAD, strip(1.0, 1.0, Vec::new()), MASTER, &[]);
    let mut desk = Desk::of(mixer(vec![left, right]));

    assert_heard(desk.hear(&[(LEAD, [0.5, 0.5])]), [0.5, 0.0]);
    assert_heard(desk.hear(&[(PAD, [0.5, 0.5])]), [0.0, 0.5]);
}

#[test]
fn a_rack_that_outputs_into_another_is_heard_through_the_others_strip() {
    let lead = playing(LEAD, unity(), StripRef::Rack(ROOM), &[]);
    let room = bus(ROOM, strip(0.5, -1.0, Vec::new()), MASTER, &[]);
    // The order racks are held in is not the order sound runs through them.
    let mut desk = Desk::of(mixer(vec![room, lead]));

    assert_heard(desk.hear(&[(LEAD, [0.8, 0.8])]), [0.4, 0.0]);
}

#[test]
fn a_rack_with_an_instrument_also_mixes_what_others_play_into_it() {
    let lead = playing(LEAD, unity(), StripRef::Rack(PAD), &[]);
    let pad = playing(PAD, strip(0.5, 0.0, Vec::new()), MASTER, &[]);
    let mut desk = Desk::of(mixer(vec![lead, pad]));

    let heard = desk.hear(&[(LEAD, [0.2, 0.2]), (PAD, [0.4, 0.4])]);

    assert_heard(heard, [0.3, 0.3]);
}

#[test]
fn a_send_adds_a_share_of_what_leaves_the_fader_before_the_pan() {
    let lead = playing(LEAD, strip(0.5, -1.0, Vec::new()), MASTER, &[(ROOM, 0.5)]);
    let room = bus(ROOM, unity(), MASTER, &[]);
    let mut desk = Desk::of(mixer(vec![lead, room]));

    let heard = desk.hear(&[(LEAD, [0.8, 0.8])]);

    // On the left, the lead itself and its send; on the right, the send alone.
    assert_heard(heard, [0.4 + 0.2, 0.2]);
}

#[test]
fn level_is_not_clamped_anywhere_on_the_way() {
    let lead = playing(LEAD, strip(2.0, 0.0, Vec::new()), MASTER, &[]);
    let mut desk = Desk::of(mixer(vec![lead]));

    assert_heard(desk.hear(&[(LEAD, [1.5, -1.5])]), [3.0, -3.0]);
}

#[test]
fn a_level_that_is_not_a_number_or_has_no_end_is_silence_where_a_strip_hands_it_on() {
    // The most a level holds goes through a strip at unity as it came.
    let most = [f32::MAX, -f32::MAX];
    let lead = playing(LEAD, unity(), MASTER, &[]);
    let mut desk = Desk::of(mixer(vec![lead]));
    assert_heard(desk.hear(&[(LEAD, most)]), most);
    assert_heard(desk.hear(&[(LEAD, [f32::NAN, f32::INFINITY])]), [0.0, 0.0]);

    // A fader that doubles it lifts it past any level, and the strip hands on silence.
    let lead = playing(LEAD, strip(2.0, 0.0, Vec::new()), MASTER, &[]);
    let mut desk = Desk::of(mixer(vec![lead]));
    assert_heard(desk.hear(&[(LEAD, most)]), [0.0, 0.0]);
    assert_heard(desk.hear(&[(LEAD, [1.5, -0.25])]), [3.0, -0.5]);
}

#[test]
fn a_muted_rack_passes_nothing_on_and_what_plays_into_it_is_still_heard_where_it_is_sent() {
    let racks = || {
        let lead = playing(LEAD, unity(), StripRef::Rack(PAD), &[(ROOM, 0.5)]);
        let pad = playing(PAD, unity(), MASTER, &[(ROOM, 0.5)]);
        let room = bus(ROOM, unity(), MASTER, &[]);
        mixer(vec![lead, pad, room])
    };
    let played = [(LEAD, [0.4, 0.4]), (PAD, [0.1, 0.1])];

    // The lead through the pad and by its send, and the pad with the lead in it by
    // its output and by its send.
    let mut all = Desk::of(racks());
    assert_heard(all.hear(&played), [0.2 + 0.5 + 0.25, 0.2 + 0.5 + 0.25]);

    // Nothing leaves the pad by its output or by its send, and the lead is still
    // heard by its own send.
    let mut without_pad = Desk::flagged(racks(), muted(&[StripRef::Rack(PAD)]));
    assert_heard(without_pad.hear(&played), [0.2, 0.2]);

    let mut without_lead = Desk::flagged(racks(), muted(&[StripRef::Rack(LEAD)]));
    assert_heard(without_lead.hear(&played), [0.1 + 0.05, 0.1 + 0.05]);
}

#[test]
fn while_a_rack_is_soloed_the_instrument_of_a_rack_it_plays_through_is_silent() {
    let lead = playing(LEAD, unity(), StripRef::Rack(PAD), &[]);
    let pad = playing(PAD, strip(0.5, 0.0, Vec::new()), MASTER, &[]);
    let mut desk = Desk::flagged(mixer(vec![lead, pad]), soloed(&[LEAD]));

    let heard = desk.hear(&[(LEAD, [0.4, 0.4]), (PAD, [0.2, 0.2])]);

    assert_heard(heard, [0.2, 0.2]);
}

#[test]
fn while_a_rack_is_soloed_only_what_leads_to_it_or_from_it_is_heard() {
    let racks = || {
        let lead = playing(LEAD, unity(), MASTER, &[(ROOM, 0.5)]);
        let pad = playing(PAD, unity(), MASTER, &[(ROOM, 0.5)]);
        let room = bus(ROOM, unity(), MASTER, &[]);
        mixer(vec![lead, pad, room])
    };
    let played = [(LEAD, [0.4, 0.4]), (PAD, [0.2, 0.2])];

    // The lead alone, with its own send to the room.
    let mut lead_alone = Desk::flagged(racks(), soloed(&[LEAD]));
    assert_heard(lead_alone.hear(&played), [0.4 + 0.2, 0.4 + 0.2]);

    // The room alone: what both send it, and neither rack itself.
    let mut room_alone = Desk::flagged(racks(), soloed(&[ROOM]));
    assert_heard(room_alone.hear(&played), [0.2 + 0.1, 0.2 + 0.1]);
}

#[test]
fn a_muted_master_lets_out_only_what_is_tried_out_apart_from_the_song() {
    let lead = playing(LEAD, unity(), MASTER, &[]);
    let mut desk = Desk::flagged(mixer(vec![lead]), muted(&[MASTER]));

    assert_heard(desk.hear(&[(LEAD, [0.5, 0.5])]), [0.0, 0.0]);

    desk.voices.clear();
    desk.voices
        .preview(AUDIO_SUB_BLOCK_FRAMES)
        .fill([0.25, 0.25]);
    assert_heard(desk.mix()[0], [0.25, 0.25]);
}

#[test]
fn what_is_tried_out_apart_from_the_song_is_heard_beside_the_master_not_through_it() {
    let lead = playing(LEAD, unity(), MASTER, &[]);
    let racks = Mixer::new(strip(0.5, -1.0, Vec::new()), vec![lead], Vec::new());
    let mut desk = Desk::of(racks.expect("a mixer"));
    let slot = desk.score.sound().slot_of(LEAD).expect("the lead");

    desk.voices.clear();
    let (played, _) = desk.voices.rack(slot, false, AUDIO_SUB_BLOCK_FRAMES);
    played.fill([0.4, 0.4]);
    desk.voices
        .preview(AUDIO_SUB_BLOCK_FRAMES)
        .fill([0.25, 0.25]);

    assert_heard(desk.mix()[0], [0.2 + 0.25, 0.25]);
}

#[test]
fn what_is_tried_out_with_no_level_is_silence_beside_the_master() {
    let lead = playing(LEAD, unity(), MASTER, &[]);
    let mut desk = Desk::of(mixer(vec![lead]));
    let slot = desk.score.sound().slot_of(LEAD).expect("the lead");

    desk.voices.clear();
    let (played, _) = desk.voices.rack(slot, false, AUDIO_SUB_BLOCK_FRAMES);
    played.fill([0.4, 0.4]);
    let tried = desk.voices.preview(AUDIO_SUB_BLOCK_FRAMES);
    tried.fill([0.25, 0.25]);
    tried[0] = [f32::NAN, f32::INFINITY];
    tried[1] = [f32::NEG_INFINITY, 0.25];

    let mixed = desk.mix();
    assert_heard(mixed[0], [0.4, 0.4]);
    assert_heard(mixed[1], [0.4, 0.4 + 0.25]);
    assert_heard(mixed[2], [0.4 + 0.25, 0.4 + 0.25]);

    // When the master and what is tried out are each finite but their sum overflows,
    // the overflowing channel is silence rather than infinity.
    desk.voices.clear();
    let (played, _) = desk.voices.rack(slot, false, AUDIO_SUB_BLOCK_FRAMES);
    played.fill([0.4, 0.4]);
    played[0] = [3.0e38, -3.0e38];
    played[1] = [3.0e38, 0.4];
    let tried = desk.voices.preview(AUDIO_SUB_BLOCK_FRAMES);
    tried.fill([0.25, 0.25]);
    tried[0] = [3.0e38, -3.0e38];
    tried[1] = [3.0e38, 0.25];

    let mixed = desk.mix();
    assert_eq!(mixed[0], [0.0, 0.0]);
    assert_heard(mixed[1], [0.0, 0.4 + 0.25]);
    assert_heard(mixed[2], [0.4 + 0.25, 0.4 + 0.25]);
}

#[test]
fn an_effect_that_is_bypassed_passes_sound_as_it_is() {
    let drive = || EffectKind::Drive(DrivePatch::default());
    let through = |effect| {
        let lead = playing(LEAD, strip(1.0, 0.0, vec![effect]), MASTER, &[]);
        Desk::of(mixer(vec![lead])).hear_after(50.0, &[(LEAD, [0.5, 0.5])])
    };

    assert_heard(through(bypassed(drive())), [0.5, 0.5]);
    let driven = through(effect(drive()));
    assert!((driven[0] - 0.5).abs() > 0.01, "heard {driven:?}");
}

#[test]
fn a_strip_whose_effect_still_rings_is_heard_after_its_rack_has_gone_silent() {
    let lead = playing(LEAD, strip(1.0, 0.0, vec![echo(1.0)]), MASTER, &[]);
    let mut desk = Desk::of(mixer(vec![lead]));

    let heard = desk.record(2 * step_frames(), &[(LEAD, click())]);

    let echo = loudest(&heard);
    assert!(
        echo.abs_diff(step_frames()) < 8,
        "the echo came at frame {echo}"
    );
    assert_heard(desk.hear_after(500.0, &[]), [0.0, 0.0]);
}

#[test]
fn an_effect_that_keeps_time_follows_the_tempo() {
    let lead = playing(LEAD, strip(1.0, 0.0, vec![echo(1.0)]), MASTER, &[]);
    let mut desk = Desk::of(mixer(vec![lead]));
    desk.bpm = Bpm::clamped(BPM.as_f64() * 2.0);

    let heard = desk.record(2 * step_frames(), &[(LEAD, click())]);

    let echo = loudest(&heard);
    assert!(
        echo.abs_diff(step_frames() / 2) < 8,
        "the echo came at frame {echo}"
    );
}

#[test]
fn what_runs_beside_an_effect_that_looks_ahead_waits_for_it() {
    let racks = || {
        let lead = playing(LEAD, strip(1.0, 0.0, vec![limiter()]), MASTER, &[]);
        let pad = playing(PAD, unity(), MASTER, &[]);
        mixer(vec![lead, pad])
    };
    let frames = ahead() + 2 * AUDIO_SUB_BLOCK_FRAMES;

    assert_eq!(Desk::of(racks()).mixing.latency(), ahead());
    for rack in [LEAD, PAD] {
        let heard = Desk::of(racks()).record(frames, &[(rack, click())]);
        assert_eq!(loudest(&heard), ahead(), "{rack:?}");
    }
}

#[test]
fn a_racks_own_voices_wait_for_what_plays_into_it_late() {
    let lead = playing(
        LEAD,
        strip(1.0, 0.0, vec![limiter()]),
        StripRef::Rack(PAD),
        &[],
    );
    let pad = playing(PAD, unity(), MASTER, &[(ROOM, 1.0)]);
    let room = bus(ROOM, unity(), MASTER, &[]);
    let mut desk = Desk::of(mixer(vec![lead, pad, room]));
    let frames = ahead() + 2 * AUDIO_SUB_BLOCK_FRAMES;

    let heard = desk.record(frames, &[(PAD, click())]);

    assert_eq!(loudest(&heard), ahead());
    // Itself and its send, together.
    assert_heard(heard[ahead()], [1.0, 1.0]);
}

#[test]
fn a_send_waits_for_what_reaches_its_rack_late() {
    let lead = playing(LEAD, unity(), MASTER, &[(ROOM, 0.5)]);
    let pad = playing(
        PAD,
        strip(1.0, 0.0, vec![limiter()]),
        StripRef::Rack(ROOM),
        &[],
    );
    let room = bus(ROOM, unity(), MASTER, &[]);
    let mut desk = Desk::of(mixer(vec![lead, pad, room]));
    let frames = ahead() + 2 * AUDIO_SUB_BLOCK_FRAMES;

    let heard = desk.record(frames, &[(LEAD, click())]);

    // The lead itself and what it sends the room, in one frame and no other.
    assert_heard(heard[ahead()], [0.75, 0.75]);
    assert_heard(heard[0], [0.0, 0.0]);
}

#[test]
fn a_lane_on_a_fader_moves_its_level_from_the_first_frame_and_then_without_a_click() {
    let fader = MixerParam::Strip {
        strip: StripRef::Rack(LEAD),
        param: StripParam::Gain,
    };
    let along = |gain| StripParam::Gain.spec().normalize(gain);
    let lead = playing(LEAD, unity(), MASTER, &[]);
    let lanes = vec![lane(fader, &[along(0.5), along(0.25)])];
    let mut desk = Desk::with(mixer(vec![lead]), LiveFlags::default(), 2, lanes);
    let played = [(LEAD, [0.8, 0.8])];

    assert_heard(desk.block(&played)[0], [0.4, 0.4]);

    // It glides along a time constant of 4 ms, as any setting does: its first frame
    // moves less than a hundredth of the way, and 4 ms on, a frame at a time, it has a
    // third of the way left to go, 0.2 + 0.2 / e.
    desk.position = 1.0;
    let moving = desk.record_level(192, &played);
    assert!(
        moving[0][0] < 0.4 && moving[0][0] > 0.398,
        "a jump to {:?}",
        moving[0]
    );
    let left = moving[191][0];
    assert!((left - 0.2736).abs() < 1e-3, "{left}");
    assert_heard(desk.hear_after(200.0, &played), [0.2, 0.2]);
}

#[test]
fn a_lane_that_shapes_a_strips_level_lets_through_a_share_of_what_its_fader_gives() {
    let lead = playing(LEAD, strip(0.5, 0.0, Vec::new()), MASTER, &[]);
    let lanes = vec![lane(MixerTarget::GainScale(StripRef::Rack(LEAD)), &[0.5])];
    let mut desk = Desk::with(mixer(vec![lead]), LiveFlags::default(), 1, lanes);

    assert_heard(desk.hear(&[(LEAD, [0.8, 0.8])]), [0.2, 0.2]);
}

#[test]
fn a_lane_on_a_send_moves_how_much_is_sent() {
    let send = MixerParam::Send {
        rack: LEAD,
        target: ROOM,
    };
    let lead = playing(LEAD, unity(), MASTER, &[(ROOM, 1.0)]);
    let room = bus(ROOM, unity(), MASTER, &[]);
    let lanes = vec![lane(send, &[0.0, 0.5])];
    let mut desk = Desk::with(mixer(vec![lead, room]), LiveFlags::default(), 2, lanes);
    let played = [(LEAD, [0.4, 0.4])];

    assert_heard(desk.hear(&played), [0.4, 0.4]);
    desk.position = 1.0;
    assert_heard(desk.hear_after(200.0, &played), [0.6, 0.6]);
}

#[test]
fn a_lane_on_a_parameter_of_an_effect_moves_it() {
    let mix = MixerParam::Effect {
        device: FIRST,
        param: EffectParam::Mix,
    };
    let heard_with = |lanes| {
        let lead = playing(LEAD, strip(1.0, 0.0, vec![echo(1.0)]), MASTER, &[]);
        let mut desk = Desk::with(mixer(vec![lead]), LiveFlags::default(), 1, lanes);
        // Before the echo of anything has come round.
        desk.hear_after(60.0, &[(LEAD, [0.5, 0.5])])
    };

    assert_heard(heard_with(Vec::new()), [0.0, 0.0]);
    assert_heard(heard_with(vec![lane(mix, &[0.0])]), [0.5, 0.5]);
}

/// The lead and the pad, and a room the lead outputs into whose level an envelope
/// pulls all the way down. The envelope listens for `lane`.
fn room_closed_by_notes(lane: Option<LaneId>) -> Desk {
    let level = ModTarget::Strip {
        param: StripParam::Gain,
    };
    let lead = playing(LEAD, unity(), StripRef::Rack(ROOM), &[]);
    let pad = playing(PAD, strip(0.0, 0.0, Vec::new()), MASTER, &[]);
    let room = bus(ROOM, moved_strip(opening(), lane, level, -1.0), MASTER, &[]);
    Desk::of(mixer(vec![lead, pad, room]))
}

#[test]
fn a_modulator_is_started_by_a_note_that_sounds_through_its_strip_and_moves_what_it_is_linked_to() {
    let played = [(LEAD, [0.5, 0.5])];
    let mut desk = room_closed_by_notes(None);
    assert_heard(desk.hear(&played), [0.5, 0.5]);

    desk.strike(PAD, None);
    assert_heard(desk.hear_after(HELD_MS / 2.0, &played), [0.5, 0.5]);

    desk.strike(LEAD, None);
    assert_closed(desk.hear_after(HELD_MS / 2.0, &played));
    // The note is let go, and the envelope closes again.
    assert_heard(desk.hear_after(HELD_MS * 2.0, &played), [0.5, 0.5]);
}

#[test]
fn a_modulator_that_listens_for_a_lane_is_started_by_its_notes_wherever_they_sound() {
    let played = [(LEAD, [0.5, 0.5])];
    let mut desk = room_closed_by_notes(Some(KICKS));

    desk.strike(LEAD, Some(HATS));
    desk.strike(LEAD, None);
    assert_heard(desk.hear_after(HELD_MS / 2.0, &played), [0.5, 0.5]);

    desk.strike(PAD, Some(KICKS));
    assert_closed(desk.hear_after(HELD_MS / 2.0, &played));
}

#[test]
fn a_modulator_that_runs_by_itself_moves_what_it_is_linked_to_without_any_note() {
    let sweep = ModKind::Lfo(LfoModule {
        rate_hz: 10.0,
        ..LfoModule::default()
    });
    let pan = ModTarget::Strip {
        param: StripParam::Pan,
    };
    let lead = playing(LEAD, moved_strip(sweep, None, pan, 1.0), MASTER, &[]);
    let mut desk = Desk::of(mixer(vec![lead]));

    let heard = desk.record_level((0.2 * RATE) as usize, &[(LEAD, [0.5, 0.5])]);

    for side in 0..2 {
        let levels = heard.iter().map(|frame| frame[side]);
        let quietest = levels.clone().fold(f32::MAX, f32::min);
        let loudest = levels.fold(f32::MIN, f32::max);
        assert!(quietest < 0.05 && loudest > 0.49, "{quietest} to {loudest}");
    }
}

#[test]
fn a_note_moves_an_lfo_only_when_the_lfo_starts_again_with_each_note() {
    // What the lead's fader gives of a steady level over a tenth of a second from a
    // note partway into a block, with or without the note. An LFO sweeps the fader,
    // behind a limiter, so a note's sound reaches the fader later than the note.
    let heard = |retrigger: bool, struck: bool| {
        let sweep = ModKind::Lfo(LfoModule {
            rate_hz: 10.0,
            retrigger,
            ..LfoModule::default()
        });
        let by = id!(ModulatorId(1));
        let modulator = Modulator::new(by, named("Lfo"), sweep, false, None);
        let fader = ModTarget::Strip {
            param: StripParam::Gain,
        };
        let link = ModLink::new(id!(LinkId(1)), by, fader, -0.5).expect("a link");
        let modulators = vec![modulator.expect("a modulator")];
        let lead = Strip::new(
            named("Lead"),
            vec![limiter()],
            modulators,
            vec![link],
            1.0,
            0.0,
        );
        let lead = playing(LEAD, lead.expect("a strip"), MASTER, &[]);
        let mut desk = Desk::of(mixer(vec![lead]));
        let played = [(LEAD, [0.5, 0.5])];
        desk.record_level(4_800 + 10, &played);
        if struck {
            desk.strike(LEAD, None);
        }
        desk.record_level(4_800, &played)
    };

    assert!(heard(false, true) == heard(false, false));
    assert!(heard(true, true) != heard(true, false));
}

#[test]
fn a_link_moves_a_parameter_of_an_effect() {
    let mix = ModTarget::Effect {
        device: FIRST,
        param: EffectParam::Mix,
    };
    let by = id!(ModulatorId(1));
    let modulator = Modulator::new(by, named("Env"), opening(), false, None);
    let link = ModLink::new(id!(LinkId(1)), by, mix, 1.0).expect("a link");
    let moved = Strip::new(
        named("Lead"),
        vec![echo(0.0)],
        vec![modulator.expect("a modulator")],
        vec![link],
        1.0,
        0.0,
    );
    let lead = playing(LEAD, moved.expect("a strip"), MASTER, &[]);
    let mut desk = Desk::of(mixer(vec![lead]));
    let played = [(LEAD, [0.5, 0.5])];
    assert_heard(desk.hear_after(30.0, &played), [0.5, 0.5]);

    desk.strike(LEAD, None);

    // Nothing but the echo, which has not come round yet.
    let heard = desk.hear_after(60.0, &played);
    assert!(heard[0] < 0.05, "heard {heard:?}");
}

fn duck(lane: LaneId, target: StripRef) -> Duck {
    Duck::new(id!(DuckId(1)), named("Duck"), lane, target, 1.0, 100.0).expect("a duck")
}

#[test]
fn a_note_on_a_ducks_lane_presses_its_strip_down_and_the_strip_recovers() {
    for target in [StripRef::Rack(LEAD), MASTER] {
        let lead = playing(LEAD, unity(), MASTER, &[]);
        let racks = Mixer::new(unity(), vec![lead], vec![duck(KICKS, target)]);
        let mut desk = Desk::of(racks.expect("a mixer"));
        let played = [(LEAD, [0.5, 0.5])];
        assert_heard(desk.hear(&played), [0.5, 0.5]);

        desk.strike(LEAD, Some(HATS));
        assert_heard(desk.hear_after(5.0, &played), [0.5, 0.5]);

        // It presses along a time constant of 1 ms: a millisecond on, a frame at a
        // time, its level is about 1 / e, a little more as its curve rises again.
        desk.strike(LEAD, Some(KICKS));
        let pressing = desk.record_level(48, &played)[47][0];
        assert!((pressing - 0.1875).abs() < 1e-3, "{target:?}: {pressing}");
        let pressed = desk.hear_after(5.0, &played);
        assert!(pressed[0] < 0.1, "{target:?}: heard {pressed:?}");
        assert_heard(desk.hear_after(150.0, &played), [0.5, 0.5]);
    }
}

#[test]
fn a_duck_lets_its_strip_all_the_way_back_up_along_its_press_time() {
    // A duck all the way down that recovers in 100 ms, following its curve a
    // millisecond behind: from 95 ms on, where the curve has a twentieth of the way to
    // rise, a frame moves a steady half by less than 1.5e-5, until it is back where it
    // was.
    let lead = playing(LEAD, unity(), MASTER, &[]);
    let racks = Mixer::new(unity(), vec![lead], vec![duck(KICKS, StripRef::Rack(LEAD))]);
    let mut desk = Desk::of(racks.expect("a mixer"));
    let played = [(LEAD, [0.5, 0.5])];
    desk.hear_after(100.0, &played);
    desk.strike(LEAD, Some(KICKS));
    let heard = desk.record_level(9_600, &played);
    let steps = heard[4_560..]
        .windows(2)
        .map(|pair| (pair[1][0] - pair[0][0]).abs());
    let largest = steps.fold(0.0, f32::max);
    assert!(largest < 1.5e-5, "a step of {largest}");
    assert_eq!(heard[9_599], [0.5, 0.5]);
}

#[test]
fn a_duck_presses_when_the_sound_of_its_note_reaches_the_fader() {
    let lead = playing(LEAD, strip(1.0, 0.0, vec![limiter()]), MASTER, &[]);
    let racks = Mixer::new(unity(), vec![lead], vec![duck(KICKS, StripRef::Rack(LEAD))]);
    let mut desk = Desk::of(racks.expect("a mixer"));
    let played = [(LEAD, [0.5, 0.5])];
    desk.hear_after(100.0, &played);

    desk.strike(LEAD, Some(KICKS));
    let heard = desk.record_level(ahead() + 4 * AUDIO_SUB_BLOCK_FRAMES, &played);

    let pressed = heard.iter().position(|frame| frame[0] < 0.45);
    let pressed = pressed.expect("the press");
    assert!(
        (ahead()..ahead() + AUDIO_SUB_BLOCK_FRAMES).contains(&pressed),
        "pressed at frame {pressed}, and its sound is {} frames late",
        ahead()
    );
}

/// An envelope that opens at once and stays open while its note is held.
fn opening_at_once() -> ModKind {
    ModKind::Env(EnvModule {
        attack_ms: 0.1,
        sustain: 1.0,
        release_ms: 20.0,
        ..EnvModule::default()
    })
}

/// A compressor that leaves what goes through it as it is, until its makeup is
/// moved.
fn level_compressor(id: EffectId) -> EffectDevice {
    let patch = CompressorPatch {
        threshold_db: 0.0,
        ratio: 1.0,
        makeup_db: 0.0,
        mix: 1.0,
        ..CompressorPatch::default()
    };
    let kind = EffectKind::Compressor(patch);
    EffectDevice::new(id, named("Level"), false, kind).expect("settings of the kind")
}

/// The lead's strip with these effects, and an envelope that opens at once on a note
/// of the kicks' lane linked to `target` by `amount`.
fn moved_by_kicks(chain: Vec<EffectDevice>, (target, amount): (ModTarget, f32)) -> Strip {
    let by = id!(ModulatorId(1));
    let modulator = Modulator::new(by, named("Env"), opening_at_once(), false, Some(KICKS));
    let link = ModLink::new(id!(LinkId(1)), by, target, amount).expect("a link");
    let modulators = vec![modulator.expect("a modulator")];
    Strip::new(named("Lead"), chain, modulators, vec![link], 1.0, 0.0).expect("a strip")
}

/// How many frames after a note on the kicks' lane, struck partway into a block,
/// what is heard of a steady level the lead plays first moves.
fn moved_after_a_kick(mixer: Mixer) -> usize {
    let mut desk = Desk::of(mixer);
    let played = [(LEAD, [0.5, 0.5])];
    desk.record_level(4_800 + 10, &played);
    let steady = desk.record_level(1, &played)[0];

    desk.strike(LEAD, Some(KICKS));
    let heard = desk.record_level(ahead() + 4 * AUDIO_SUB_BLOCK_FRAMES, &played);
    let moved = |frame: &[f32; 2]| (0..2).any(|side| (frame[side] - steady[side]).abs() > 1e-6);
    heard.iter().position(moved).expect("what the note moves")
}

/// How many frames after a note on the kicks' lane what the lead's strip gives of a
/// steady level first moves: the lead's strip has these effects, and a modulator
/// linked to `target` or a duck under the kicks.
fn moved_on_the_lead(chain: Vec<EffectDevice>, target: Option<(ModTarget, f32)>) -> usize {
    let (lead, ducks) = match target {
        Some(target) => (moved_by_kicks(chain, target), vec![]),
        None => {
            let lead = Strip::new(named("Lead"), chain, vec![], vec![], 1.0, 0.0);
            (
                lead.expect("a strip"),
                vec![duck(KICKS, StripRef::Rack(LEAD))],
            )
        }
    };
    let lead = playing(LEAD, lead, MASTER, &[]);
    moved_after_a_kick(Mixer::new(unity(), vec![lead], ducks).expect("a mixer"))
}

#[test]
fn a_note_moves_a_strip_on_the_frame_its_sound_reaches_what_it_moves() {
    let fader = ModTarget::Strip {
        param: StripParam::Gain,
    };
    let level = id!(EffectId(2));
    let makeup = ModTarget::Effect {
        device: level,
        param: EffectParam::Makeup,
    };
    let after_the_limiter = || vec![limiter(), level_compressor(level)];
    let before_the_limiter = || vec![level_compressor(level), limiter()];

    // The sound comes out of the strip as late as the limiter looks ahead, and so
    // does every change a note makes to it: a duck's, and a modulator's on the
    // fader or on an effect, wherever the effect is.
    let ducked = moved_on_the_lead(vec![limiter()], None);
    assert_eq!(ducked, ahead());
    let faded = moved_on_the_lead(vec![limiter()], Some((fader, -1.0)));
    assert_eq!(faded, ahead());
    let lowered = moved_on_the_lead(after_the_limiter(), Some((makeup, -0.5)));
    assert_eq!(lowered, ahead());
    let lowered = moved_on_the_lead(before_the_limiter(), Some((makeup, -0.5)));
    assert_eq!(lowered, ahead());
}

#[test]
fn a_note_moves_a_strips_fader_pan_and_sends_each_on_the_frame_its_sound_reaches_them() {
    let fader = ModTarget::Strip {
        param: StripParam::Gain,
    };
    let pan = ModTarget::Strip {
        param: StripParam::Pan,
    };
    let send = ModTarget::Send { target: ROOM };
    let level = id!(EffectId(2));
    let makeup = ModTarget::Effect {
        device: level,
        param: EffectParam::Makeup,
    };
    // The pad reaches the room through one limiter and the room reaches the master
    // through another, so what the lead sends the room waits for one of them and
    // what it gives the master waits for both. Its effect and its fader move what
    // it gives before either wait, its send after the first and its pan after both,
    // and so every change is heard as the note's sound is, once both have passed.
    for moved in [(makeup, -0.5), (fader, -1.0), (send, -1.0), (pan, 1.0)] {
        let lead = moved_by_kicks(vec![level_compressor(level)], moved);
        let lead = playing(LEAD, lead, MASTER, &[(ROOM, 0.5)]);
        let pad = playing(
            PAD,
            strip(1.0, 0.0, vec![limiter()]),
            StripRef::Rack(ROOM),
            &[],
        );
        let limiter = EffectKind::Limiter(LimiterPatch::default());
        let limiter = EffectDevice::new(id!(EffectId(3)), named("Limiter"), false, limiter);
        let room = strip(1.0, 0.0, vec![limiter.expect("settings of the kind")]);
        let room = bus(ROOM, room, MASTER, &[]);

        let heard = moved_after_a_kick(mixer(vec![lead, pad, room]));

        assert_eq!(heard, 2 * ahead(), "{:?}", moved.0);
    }
}

#[test]
fn a_modulator_moves_each_thing_it_is_linked_to_when_a_notes_sound_reaches_that_thing() {
    // An envelope moves the makeup of an effect before the lead's limiter and the
    // fader after it: it moves each as a separate envelope moving only that one
    // would, the effect as the note is struck and the fader once the limiter has
    // given the note's sound out.
    let level = id!(EffectId(2));
    let makeup = ModTarget::Effect {
        device: level,
        param: EffectParam::Makeup,
    };
    let fader = ModTarget::Strip {
        param: StripParam::Gain,
    };
    let heard = |envelopes: &[&[(ModTarget, f32)]]| {
        let mut modulators = Vec::new();
        let mut links = Vec::new();
        for (from, linked) in envelopes.iter().enumerate() {
            let by = ModulatorId::new(from as u16 + 1).expect("an identity");
            let env = Modulator::new(by, named("Env"), opening_at_once(), false, Some(KICKS));
            modulators.push(env.expect("a modulator"));
            for &(target, amount) in linked.iter() {
                let id = LinkId::new(links.len() as u16 + 1).expect("an identity");
                links.push(ModLink::new(id, by, target, amount).expect("a link"));
            }
        }
        let chain = vec![level_compressor(level), limiter()];
        let lead = Strip::new(named("Lead"), chain, modulators, links, 1.0, 0.0);
        let lead = playing(LEAD, lead.expect("a strip"), MASTER, &[]);
        let mut desk = Desk::of(mixer(vec![lead]));
        let played = [(LEAD, [0.5, 0.5])];
        desk.record_level(4_800 + 10, &played);
        desk.strike(LEAD, Some(KICKS));
        desk.record_level(ahead() + 4 * AUDIO_SUB_BLOCK_FRAMES, &played)
    };
    let both = [(makeup, 0.25), (fader, -0.5)];

    let one = heard(&[&both]);

    assert!(one == heard(&[&both[..1], &both[1..]]));
    assert!(one == heard(&[&both[1..], &both[..1]]));
    let steady = one[0];
    let moved = one.iter().position(|frame| frame != &steady);
    assert_eq!(moved, Some(ahead()));
}

#[test]
fn notes_a_modulator_waits_to_hear_are_heard_in_the_order_they_were_struck() {
    // The lead's fader is closed by an envelope while the note it last heard is held.
    // More notes are struck together than the envelope can wait to hear at once,
    // the last held longest, and the fader stays closed for as long as the last is
    // held, whether the envelope hears them at once or behind a limiter.
    let fader = ModTarget::Strip {
        param: StripParam::Gain,
    };
    let closed_for = |chain: Vec<EffectDevice>| {
        let lead = playing(LEAD, moved_by_kicks(chain, (fader, -1.0)), MASTER, &[]);
        let mut desk = Desk::of(mixer(vec![lead]));
        let played = [(LEAD, [0.5, 0.5])];
        desk.record_level(4_800 + 10, &played);
        for held_ms in [5.0, 5.0, 5.0, 5.0, 50.0] {
            desk.strike_held(LEAD, Some(KICKS), held_ms);
        }
        let heard = desk.record_level(ahead() + (0.1 * RATE) as usize, &played);
        let shut = |frame: &[f32; 2]| frame[0] < 0.25;
        let from = heard.iter().position(shut).expect("a fader that closes");
        let to = heard.iter().rposition(shut).expect("a fader that closes");
        to - from
    };

    let at_once = closed_for(Vec::new());
    let behind = closed_for(vec![limiter()]);

    assert!(at_once > (0.05 * RATE) as usize, "closed for {at_once}");
    assert!(at_once.abs_diff(behind) <= 1, "{behind} against {at_once}");
}

#[test]
fn mixing_asks_the_heap_for_nothing() {
    use cadence_sound::mixer::EffectKindTag;
    let chain = |from: u64, kinds: [EffectKindTag; 4]| {
        let effect = |(at, kind): (usize, &EffectKindTag)| {
            let id = EffectId::new(from + at as u64).expect("an identity");
            EffectDevice::of(id, named("Effect"), *kind)
        };
        kinds.iter().enumerate().map(effect).collect::<Vec<_>>()
    };
    use EffectKindTag::{Chorus, Compressor, Delay, Drive, Eq, Filter, Limiter, Reverb};
    let level = ModTarget::Strip {
        param: StripParam::Gain,
    };
    let by = id!(ModulatorId(1));
    let modulator = Modulator::new(by, named("Env"), opening(), false, None);
    let link = ModLink::new(id!(LinkId(1)), by, level, -0.5).expect("a link");
    let lead_strip = Strip::new(
        named("Lead"),
        chain(1, [Eq, Filter, Drive, Compressor]),
        vec![modulator.expect("a modulator")],
        vec![link],
        1.0,
        0.0,
    );
    let lead = playing(LEAD, lead_strip.expect("a strip"), MASTER, &[(ROOM, 0.5)]);
    let room = bus(
        ROOM,
        strip(1.0, 0.0, chain(5, [Chorus, Delay, Reverb, Limiter])),
        MASTER,
        &[],
    );
    let racks = Mixer::new(unity(), vec![lead, room], vec![duck(KICKS, MASTER)]);
    let fader = MixerParam::Strip {
        strip: StripRef::Rack(LEAD),
        param: StripParam::Gain,
    };
    let cutoff = MixerParam::Effect {
        device: id!(EffectId(2)),
        param: EffectParam::Cutoff,
    };
    let lanes = vec![lane(fader, &[0.5, 0.7]), lane(cutoff, &[0.2, 0.9])];
    let mut desk = Desk::with(racks.expect("a mixer"), LiveFlags::default(), 2, lanes);
    let played = [(LEAD, [0.5, 0.5])];
    desk.hear(&played);

    assert_no_heap_operations(|| {
        desk.strike(LEAD, Some(KICKS));
        for block in 0..40 {
            desk.position = f64::from(block) * 0.05;
            let heard = desk.hear(&played);
            assert!(heard[0].is_finite() && heard[1].is_finite());
        }
    });
    assert_ne!(desk.hear(&played), [0.0, 0.0]);
}

/// A pattern of sixteen steps a bar that opens a filter on the steps `opens` picks.
fn pattern(opens: impl Fn(usize) -> bool) -> CompiledFilterPattern {
    let mut steps = [0; MAX_FILTER_ENV_STEPS];
    for (step, level) in steps.iter_mut().enumerate() {
        *level = if opens(step) { 127 } else { 0 };
    }
    CompiledFilterPattern {
        resolution: 16,
        length: 16,
        smooth_attack: false,
        steps,
    }
}

const EVERY_STEP: GrooveSlot = GrooveSlot::FIRST;

/// The slots of the grooves the filter tests are given, after the first.
fn slot(slot: u8) -> GrooveSlot {
    GrooveSlot::new(slot).expect("a slot")
}

const NO_STEP: u8 = 1;
const NINTH_STEP: u8 = 2;

/// How loud a tone well above a filter's cutoff comes through the lead's strip over
/// a bar, when the strip has a low-pass filter whose envelope opens it by four
/// octaves. `set` finishes the filter, and `follow` gives the pattern of a node it
/// follows.
fn through_a_filter(
    set: impl Fn(&mut FilterEffect),
    follow: impl Fn(NodeId) -> CompiledFilterPattern,
) -> f32 {
    let mut filter = FilterEffect {
        patch: FilterPatch {
            cutoff_hz: 150.0,
            resonance: 0.0,
            env_amount: 4.0,
            ..FilterPatch::default()
        },
        ..FilterEffect::default()
    };
    set(&mut filter);
    let lead = playing(
        LEAD,
        strip(1.0, 0.0, vec![effect(EffectKind::Filter(filter))]),
        MASTER,
        &[],
    );
    let grooves = Arc::from([
        pattern(|_| true),
        pattern(|_| false),
        pattern(|step| step == 8),
    ]);
    let follow = |node| Ok::<_, NodeId>(follow(node));
    let sound = Sound::new(mixer(vec![lead]), LiveFlags::default(), grooves, 16, follow);
    let mut desk = Desk::over(sound.expect("a sound"));
    // A square wave of 1500 Hz.
    let mut tone = [[0.5; 2]; AUDIO_SUB_BLOCK_FRAMES];
    for (frame, sound) in tone.iter_mut().enumerate() {
        if frame / 16 % 2 == 1 {
            *sound = [-0.5; 2];
        }
    }
    let mut loudest = 0.0_f32;
    for block in 0..16 * step_frames() / AUDIO_SUB_BLOCK_FRAMES {
        desk.position = (block * AUDIO_SUB_BLOCK_FRAMES) as f64 / step_frames() as f64;
        for heard in desk.block_of(&[(LEAD, tone)]) {
            loudest = loudest.max(heard[0].abs());
        }
    }
    loudest
}

#[test]
fn a_filters_envelope_plays_the_pattern_in_its_slot_of_the_grooves() {
    let playing = |slot| {
        through_a_filter(
            move |filter| filter.env_pattern = slot,
            |_| pattern(|_| false),
        )
    };
    let shut = playing(slot(NO_STEP));

    assert!(playing(EVERY_STEP) > 2.0 * shut);
    // A step the pattern reaches only as the song moves on.
    assert!(playing(slot(NINTH_STEP)) > 2.0 * shut);
}

#[test]
fn a_filter_that_follows_a_node_plays_the_pattern_the_node_makes() {
    let node = id!(NodeId(9));
    let follows = |filter: &mut FilterEffect| {
        filter.env_pattern = slot(NO_STEP);
        filter.env_node_id = Some(node);
    };
    let made = |followed| pattern(move |_| followed == node);

    let shut = through_a_filter(follows, |_| pattern(|_| false));
    let opening = through_a_filter(follows, made);

    assert!(opening > 2.0 * shut, "{opening} against {shut}");
}
