//! One strip being mixed: what reaches it gathered, run through its chain, levelled,
//! and passed on.

use super::align::{waited, Held};
use super::insert::{Insert, Moment};
use super::modulation::{Modulation, Strike};
use super::value::{Driven, Reading};
use crate::frames::{first, first_mut};
use crate::lanes::LanePos;
use crate::voices::Block;
use cadence_dsp::finite::sanitize_frame;
use cadence_dsp::gain::{apply_fader_gain, pan_stereo_balance};
use cadence_dsp::rate::AUDIO_SUB_BLOCK_FRAMES;
use cadence_dsp::smooth::{Pace, Smooth};
use cadence_id::RackId;
use cadence_playback::sound::{MixerTarget, Slot, Sound};
use cadence_sound::mixer::{
    Heard, MixerParam, ModTarget, Rack, RackSend, Strip, StripParam, StripRef,
};
use std::num::NonZeroUsize;

/// One block of stereo sound.
pub(super) type Frames = [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES];

/// The level a strip no duck presses is left at, frame by frame.
const UNPRESSED: [f32; AUDIO_SUB_BLOCK_FRAMES] = [1.0; AUDIO_SUB_BLOCK_FRAMES];

/// The strips a rack's sound goes on into: the one it outputs into, and those it
/// sends to.
pub(super) fn feeds(rack: &Rack) -> impl Iterator<Item = StripRef> + '_ {
    let sends = rack
        .sends()
        .iter()
        .map(|send| StripRef::Rack(send.target()));
    std::iter::once(rack.output()).chain(sends)
}

/// A strip as it stands among the strips: its place, its effects, and how many frames
/// after a note its sound reaches each strip and leaves it.
pub(super) struct Placed<'a> {
    pub at: usize,
    pub chain: Box<[Insert]>,
    pub arrives: &'a [usize],
    pub leaves: &'a [usize],
}

impl Placed<'_> {
    /// How late sound reaches this strip.
    fn arrives(&self) -> usize {
        self.arrives.get(self.at).copied().unwrap_or(0)
    }

    /// How long what leaves this strip for the strip at `to` waits for what reaches
    /// that one later.
    fn wait_for(&self, to: usize) -> usize {
        let leaves = self.leaves.get(self.at).copied().unwrap_or(0);
        let there = self.arrives.get(to).copied().unwrap_or(leaves);
        there.saturating_sub(leaves)
    }
}

/// What every strip is given for one block.
pub(super) struct Pass<'a> {
    pub moment: Moment<'a>,
    /// Where lanes stood at the start of a fresh ramped interval so strip levels and
    /// effects snap there before arming their ramp to `moment`.
    pub start_lanes: Option<LanePos>,
    /// How strip levels and effects move toward `moment`.
    pub pace: Pace,
    pub voices: &'a Block,
    pub frames: usize,
    /// The share of the way to where it is sent that a level moves each frame when gliding.
    pub glide: f32,
    /// Whether nothing has been mixed yet, so that every level starts where it is
    /// sent.
    pub fresh: bool,
    /// Whether what moves by itself is read on the block's first frame.
    pub reads: bool,
}

/// The sound of everything that feeds a strip, for one block.
struct Gathered {
    sound: Frames,
    fed: bool,
}

impl Gathered {
    /// Where to add `frames` frames of sound: silence until something has been.
    fn open(&mut self, frames: usize) -> &mut [[f32; 2]] {
        let sound = first_mut(&mut self.sound, frames);
        if !std::mem::replace(&mut self.fed, true) {
            sound.fill([0.0; 2]);
        }
        sound
    }
}

/// The voices of a rack's instrument, as they come into its strip.
struct Voices {
    slot: Slot,
    /// Whether they are heard, with what is muted and soloed.
    heard: bool,
    /// How long they wait for what reaches the strip late.
    wait: usize,
    held: Option<Held>,
}

/// One way a strip's sound goes on into another.
struct Way {
    /// The strip it goes into, by its place among them.
    to: usize,
    /// Whether anything passes, with what is muted and soloed.
    carried: bool,
    /// How long it waits for what reaches the other strip later.
    wait: usize,
}

/// A send: a share of a rack's sound after its fader, into another rack.
struct Sent {
    way: Way,
    target: RackId,
    level: Driven,
    amount: Smooth<f32>,
}

/// A strip's pan, and the level it gives each side.
struct Pan {
    at: Smooth<f32>,
    sides: [f32; 2],
}

impl Pan {
    fn new(pan: f32) -> Self {
        let at = Smooth::new(pan);
        Self {
            sides: pan_stereo_balance(at.current()),
            at,
        }
    }

    fn snap(&mut self, pan: f32) {
        self.at.snap(pan);
        self.sides = pan_stereo_balance(self.at.current());
    }

    fn land(&mut self) {
        self.at.snap_to_target();
        self.sides = pan_stereo_balance(self.at.current());
    }

    fn advance_silent(&mut self, glide: f32, frames: usize) {
        if !self.at.is_settled() {
            self.at.advance_silent(glide, frames);
            self.sides = pan_stereo_balance(self.at.current());
        }
    }

    /// The level of each side for the next frame.
    #[inline]
    fn step(&mut self, glide: f32) -> [f32; 2] {
        if !self.at.is_settled() {
            self.sides = pan_stereo_balance(self.at.step(glide));
        }
        self.sides
    }
}

/// One strip of a sound's mixer, with everything that runs while it is mixed.
pub(super) struct Channel {
    voices: Option<Voices>,
    gathered: Gathered,
    /// Its effects, in order. Each kernel is of the kind its settings are.
    chain: Box<[Insert]>,
    modulation: Modulation,
    gain: (Driven, Smooth<f32>),
    /// The share of its fader's level that a lane shaping the level lets through.
    scale: (Driven, Smooth<f32>),
    pan: (Driven, Pan),
    sends: Box<[Sent]>,
    /// Where its sound goes. The master, which has nowhere, is what is heard.
    output: Option<Way>,
    /// What its sends and output still wait to read, when any of them waits.
    held: Option<Held>,
    /// Whether the master lets anything out. A rack's ways say it each for itself.
    open: bool,
}

impl Channel {
    /// The strip `at` of `sound`, which is `strip`, where `placed` puts it, with the
    /// ways its sound leaves by.
    fn new(
        sound: &Sound,
        (at, strip): (StripRef, &Strip),
        placed: Placed<'_>,
        (output, sends): (Option<Way>, Box<[Sent]>),
        sample_rate: f64,
    ) -> Self {
        let arrives = placed.arrives();
        let chain = placed.chain;
        // A note's sound reaches an effect once it has come through those before it
        // and the fader once it has come through them all. It reaches the pan once it
        // has also waited for what reaches the strip it outputs into later, and a send
        // once it has waited for what reaches the rack it is sent to; the master pans
        // what it lets out as it leaves.
        let through: usize = chain.iter().map(Insert::latency).sum();
        let after = |target: ModTarget| {
            let reached = match target {
                ModTarget::Effect { device, .. } => {
                    let before = chain.iter().take_while(|insert| insert.id() != device);
                    before.map(Insert::latency).sum()
                }
                ModTarget::Strip {
                    param: StripParam::Gain,
                } => through,
                ModTarget::Strip {
                    param: StripParam::Pan,
                } => through + output.as_ref().map_or(0, |way| way.wait),
                ModTarget::Send { target } => {
                    let sent = sends.iter().find(|sent| sent.target == target);
                    through + sent.map_or(0, |sent| sent.way.wait)
                }
            };
            arrives + reached
        };
        let modulation = Modulation::new(sound, at, strip, sample_rate, after);
        let ways = output.iter().chain(sends.iter().map(|sent| &sent.way));
        let longest = ways.map(|way| way.wait).max().unwrap_or(0);
        let param = |param| MixerParam::Strip { strip: at, param };
        Self {
            voices: None,
            gathered: Gathered {
                sound: [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES],
                fed: false,
            },
            chain,
            gain: (
                Driven::new(sound, param(StripParam::Gain), strip.gain()),
                Smooth::new(strip.gain()),
            ),
            scale: (
                Driven::new(sound, MixerTarget::GainScale(at), 1.0),
                Smooth::new(1.0),
            ),
            pan: (
                Driven::new(sound, param(StripParam::Pan), strip.pan()),
                Pan::new(strip.pan()),
            ),
            modulation,
            sends,
            output,
            held: Held::new(longest),
            open: true,
        }
    }

    /// The master of `sound`, where `placed` puts it, which lets sound out when
    /// `open`.
    pub fn master(sound: &Sound, open: bool, placed: Placed<'_>, sample_rate: f64) -> Self {
        let strip = (StripRef::Master, sound.mixer().master());
        Self {
            open,
            ..Self::new(sound, strip, placed, (None, Box::default()), sample_rate)
        }
    }

    /// A rack of `sound`, where `placed` puts it. `heard` says what of it is heard,
    /// and `place` where a strip is among the strips.
    pub fn rack(
        sound: &Sound,
        rack: &Rack,
        heard: &Heard,
        place: impl Fn(StripRef) -> Option<usize>,
        placed: Placed<'_>,
        sample_rate: f64,
    ) -> Self {
        let id = rack.id();
        let way = |to: StripRef| {
            let at = place(to)?;
            Some(Way {
                to: at,
                carried: heard.carries(id, to),
                wait: placed.wait_for(at),
            })
        };
        let sent = |send: &RackSend| {
            let target = send.target();
            let level = MixerParam::Send { rack: id, target };
            Some(Sent {
                way: way(StripRef::Rack(target))?,
                target,
                level: Driven::new(sound, level, send.amount()),
                amount: Smooth::new(send.amount()),
            })
        };
        let output = way(rack.output());
        let sends = rack.sends().iter().filter_map(sent).collect();
        let late = placed.arrives();
        let voices = |slot| Voices {
            slot,
            heard: heard.plays(id),
            wait: late,
            held: Held::new(late),
        };
        let voices = rack.instrument().and(sound.slot_of(id)).map(voices);
        let strip = (rack.strip_ref(), rack.strip());
        Self {
            voices,
            ..Self::new(sound, strip, placed, (output, sends), sample_rate)
        }
    }

    /// The slot of the voices that play into it, when its rack has an instrument.
    pub fn slot(&self) -> Option<Slot> {
        self.voices.as_ref().map(|voices| voices.slot)
    }

    /// Whether a note ever starts anything here.
    pub fn hears_notes(&self) -> bool {
        self.modulation.hears_notes()
    }

    /// A note for its modulators, which hear it when its sound reaches what they
    /// move.
    pub fn strike(&mut self, strike: Strike) {
        self.modulation.strike(&strike);
    }

    /// How many frames can pass, `most` at most, before a note its modulators are
    /// waiting for falls due within them.
    pub fn frames_before_due(&self, most: NonZeroUsize) -> NonZeroUsize {
        self.modulation.frames_before_due(most)
    }

    /// Snaps every strip level immediately to where it stands at `reading`.
    fn snap_levels(&mut self, reading: &Reading<'_>) {
        let Self {
            modulation,
            gain,
            scale,
            pan,
            sends,
            ..
        } = self;
        let strip = |param| modulation.pushed(ModTarget::Strip { param });
        let spec = StripParam::Gain.spec();
        gain.1
            .snap(gain.0.value(reading, strip(StripParam::Gain), spec));
        let spec = StripParam::Pan.spec();
        pan.1
            .snap(pan.0.value(reading, strip(StripParam::Pan), spec));
        scale.1.snap(scale.0.share(reading));
        for sent in sends.iter_mut() {
            let pushed = modulation.pushed(ModTarget::Send {
                target: sent.target,
            });
            let amount = sent.level.value(reading, pushed, &RackSend::LEVEL);
            sent.amount.snap(amount);
        }
    }

    /// Sends every level to where it stands at this moment. Pure lookahead lanes ramp at
    /// `pass.pace`, while targets linked to non-lookahead strip modulators keep
    /// [`Pace::Glide`] so short step-end spans never snap a modulator step into a click.
    fn aim(&mut self, pass: &Pass<'_>) {
        let reading = &pass.moment.reading;
        let Self {
            modulation,
            gain,
            scale,
            pan,
            sends,
            ..
        } = self;
        let pace_for = |target: ModTarget| {
            if modulation.targets(target) {
                Pace::Glide
            } else {
                pass.pace
            }
        };
        let gain_target = ModTarget::Strip {
            param: StripParam::Gain,
        };
        let spec = StripParam::Gain.spec();
        gain.1.aim(
            gain.0.value(reading, modulation.pushed(gain_target), spec),
            pace_for(gain_target),
        );
        let pan_target = ModTarget::Strip {
            param: StripParam::Pan,
        };
        let spec = StripParam::Pan.spec();
        pan.1.at.aim(
            pan.0.value(reading, modulation.pushed(pan_target), spec),
            pace_for(pan_target),
        );
        scale.1.aim(scale.0.share(reading), pass.pace);
        for sent in sends.iter_mut() {
            let target = ModTarget::Send {
                target: sent.target,
            };
            let pushed = modulation.pushed(target);
            let amount = sent.level.value(reading, pushed, &RackSend::LEVEL);
            sent.amount.aim(amount, pace_for(target));
        }
        if pass.fresh && pass.start_lanes.is_none() {
            self.land();
        }
    }

    /// Has every level arrive where it was sent.
    fn land(&mut self) {
        self.gain.1.snap_to_target();
        self.scale.1.snap_to_target();
        self.pan.1.land();
        for sent in self.sends.iter_mut() {
            sent.amount.snap_to_target();
        }
    }

    /// Advances every level silently across `frames` frames (O(1) for active ramps).
    fn advance_silent(&mut self, glide: f32, frames: usize) {
        self.gain.1.advance_silent(glide, frames);
        self.scale.1.advance_silent(glide, frames);
        self.pan.1.advance_silent(glide, frames);
        for sent in self.sends.iter_mut() {
            sent.amount.advance_silent(glide, frames);
        }
    }

    /// Adds what its rack's voices played to what is gathered.
    fn gather_voices(&mut self, pass: &Pass<'_>) {
        let Some(voices) = &mut self.voices else {
            return;
        };
        let frames = pass.frames;
        let played = pass.voices.sound(voices.slot);
        let played = played.and_then(|sound| sound.get(..frames));
        let played = played.filter(|_| voices.heard);
        let waiting = voices.held.as_ref().is_some_and(|held| !held.is_drained());
        if played.is_none() && !waiting {
            return;
        }
        let silence = [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES];
        let played = played.unwrap_or(first(&silence, frames));
        let into = self.gathered.open(frames);
        for (frame, into) in into.iter_mut().enumerate() {
            let [left, right] = waited(voices.held.as_ref(), played, frame, voices.wait);
            into[0] += left;
            into[1] += right;
        }
        if let Some(held) = &mut voices.held {
            held.keep(played);
        }
    }

    /// Whether nothing would come of mixing it: nothing reaches it, nothing rings in
    /// its chain, and nothing it gave is still waited for.
    fn is_asleep(&self) -> bool {
        !self.gathered.fed
            && self.held.as_ref().is_none_or(Held::is_drained)
            && self.chain.iter().all(Insert::is_quiet)
    }

    /// Mixes one block: what reaches the strip through its chain and its fader,
    /// into `sound`. `pressed` is the level ducks leave it for each frame. Says
    /// whether there is anything to pass on.
    pub fn mix(
        &mut self,
        pass: &Pass<'_>,
        pressed: Option<&[f32; AUDIO_SUB_BLOCK_FRAMES]>,
        sound: &mut Frames,
    ) -> bool {
        let frames = pass.frames;
        self.modulation.pass(frames);
        if pass.fresh {
            if let Some(start_lanes) = pass.start_lanes {
                let start_reading = Reading {
                    sound: pass.moment.reading.sound,
                    lanes: start_lanes,
                };
                self.modulation.follow(&start_reading);
                if pass.reads {
                    self.modulation.read();
                }
                self.snap_levels(&start_reading);
                for insert in self.chain.iter_mut() {
                    let device = insert.id();
                    let pushed =
                        |param| self.modulation.pushed(ModTarget::Effect { device, param });
                    insert.snap(&start_reading, pass.moment.bpm, pushed);
                }
            }
        }
        self.modulation.follow(&pass.moment.reading);
        if pass.reads {
            self.modulation.read();
        }
        self.aim(pass);
        for insert in self.chain.iter_mut() {
            let device = insert.id();
            let pushed = |param| self.modulation.pushed(ModTarget::Effect { device, param });
            let insert_pace = if insert.is_modulated() {
                Pace::Glide
            } else {
                pass.pace
            };
            insert.settle(&pass.moment, insert_pace, pushed);
        }
        self.gather_voices(pass);
        self.modulation.run(frames, pass.moment.bpm);
        if self.is_asleep() {
            for insert in self.chain.iter_mut() {
                insert.pass_silence(frames);
            }
            self.advance_silent(pass.glide, frames);
            return false;
        }
        let sound = first_mut(sound, frames);
        if std::mem::take(&mut self.gathered.fed) {
            for (sound, gathered) in sound.iter_mut().zip(&self.gathered.sound) {
                *sound = *gathered;
            }
        } else {
            sound.fill([0.0; 2]);
        }
        for insert in self.chain.iter_mut() {
            insert.process(sound);
        }
        let pressed = pressed.unwrap_or(&UNPRESSED);
        for (sound, &pressed) in sound.iter_mut().zip(pressed) {
            let gain = self.gain.1.step(pass.glide);
            let scale = self.scale.1.step(pass.glide);
            *sound = sanitize_frame(apply_fader_gain(*sound, gain, scale, pressed));
        }
        true
    }

    /// Passes a block that has been through its fader on into the strips it feeds,
    /// which are `onward`, the first of them at the place `onward_from`.
    pub fn pass_on(
        &mut self,
        pass: &Pass<'_>,
        sound: &Frames,
        onward: &mut [Channel],
        onward_from: usize,
    ) {
        let sound = first(sound, pass.frames);
        let held = self.held.as_ref();
        for sent in self.sends.iter_mut() {
            let to = onward.get_mut(sent.way.to.wrapping_sub(onward_from));
            let (Some(to), true) = (to, sent.way.carried) else {
                sent.amount.advance_silent(pass.glide, pass.frames);
                continue;
            };
            let into = to.gathered.open(pass.frames);
            for (frame, into) in into.iter_mut().enumerate() {
                let amount = sent.amount.step(pass.glide);
                let [left, right] = waited(held, sound, frame, sent.way.wait);
                into[0] += left * amount;
                into[1] += right * amount;
            }
        }
        let output = self.output.as_ref().filter(|way| way.carried);
        let to =
            output.and_then(|way| Some((way, onward.get_mut(way.to.wrapping_sub(onward_from))?)));
        match to {
            Some((way, to)) => {
                let into = to.gathered.open(pass.frames);
                for (frame, into) in into.iter_mut().enumerate() {
                    let [left, right] = self.pan.1.step(pass.glide);
                    let sound = waited(held, sound, frame, way.wait);
                    into[0] += sound[0] * left;
                    into[1] += sound[1] * right;
                }
            }
            None => self.pan.1.advance_silent(pass.glide, pass.frames),
        }
        if let Some(held) = &mut self.held {
            held.keep(sound);
        }
    }

    /// Lets a block that has been through the master's fader out, when the master
    /// is open and `sounding`; silence otherwise.
    pub fn leave(&mut self, pass: &Pass<'_>, sounding: bool, sound: &Frames, out: &mut [[f32; 2]]) {
        if !(sounding && self.open) {
            // When `!sounding`, `Channel::mix` already advanced every smoother silently.
            if sounding {
                self.pan.1.advance_silent(pass.glide, pass.frames);
            }
            out.fill([0.0; 2]);
            return;
        }
        for (out, sound) in out.iter_mut().zip(sound) {
            let [left, right] = self.pan.1.step(pass.glide);
            *out = [sound[0] * left, sound[1] * right];
        }
    }
}
