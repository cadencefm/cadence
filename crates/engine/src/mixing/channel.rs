//! One strip being mixed: what reaches it gathered, run through its chain, levelled,
//! and passed on.

use super::align::{waited, Held};
use super::insert::{Insert, Moment};
use super::modulation::{Modulation, Strike};
use super::value::{Driven, Glide};
use crate::voices::Block;
use cadence_dsp::finite::sanitize_frame;
use cadence_dsp::gain::{apply_fader_gain, pan_stereo_balance};
use cadence_dsp::rate::AUDIO_SUB_BLOCK_FRAMES;
use cadence_id::RackId;
use cadence_playback::sound::{MixerTarget, Slot, Sound};
use cadence_sound::mixer::{
    EffectDevice, Heard, MixerParam, ModTarget, Rack, RackSend, Strip, StripParam, StripRef,
};

/// One block of stereo sound.
pub(super) type Frames = [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES];

/// What every strip is given for one block.
pub(super) struct Pass<'a> {
    pub moment: Moment<'a>,
    pub voices: &'a Block,
    pub frames: usize,
    /// The share of the way to where it is sent that a level moves each frame.
    pub glide: f32,
    /// Whether nothing has been mixed yet, so that every level starts where it is
    /// sent.
    pub fresh: bool,
}

/// The sound of everything that feeds a strip, for one block.
struct Gathered {
    sound: Frames,
    fed: bool,
}

impl Gathered {
    /// Where to add `frames` frames of sound: silence until something has been.
    fn open(&mut self, frames: usize) -> &mut [[f32; 2]] {
        if !self.fed {
            self.sound[..frames].fill([0.0; 2]);
            self.fed = true;
        }
        &mut self.sound[..frames]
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
    amount: Glide,
}

/// A strip's pan, and the level it gives each side.
struct Pan {
    at: Glide,
    sides: [f32; 2],
}

impl Pan {
    fn new(pan: f32) -> Self {
        Self {
            at: Glide::at(pan),
            sides: pan_stereo_balance(pan),
        }
    }

    fn land(&mut self) {
        self.at.land();
        self.sides = pan_stereo_balance(self.at.now());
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
    gain: (Driven, Glide),
    /// The share of its fader's level that a lane shaping the level lets through.
    scale: (Driven, Glide),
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
    fn new(sound: &Sound, at: StripRef, strip: &Strip, sample_rate: f64) -> Self {
        let links = strip.links();
        let insert = |effect: &EffectDevice| {
            let device = effect.id();
            let target = |param| ModTarget::Effect { device, param };
            let linked = |param| links.iter().any(|link| link.target() == target(param));
            Insert::new(sound, effect, sample_rate, linked)
        };
        let chain: Box<[Insert]> = strip.chain().iter().map(insert).collect();
        // The sound reaches an effect once it has come through those before it, and
        // the fader and the sends once it has come through them all.
        let lag = |target: ModTarget| {
            let before = |insert: &&Insert| match target {
                ModTarget::Effect { device, .. } => insert.id() != device,
                ModTarget::Strip { .. } | ModTarget::Send { .. } => true,
            };
            chain.iter().take_while(before).map(Insert::latency).sum()
        };
        let modulation = Modulation::new(sound, at, strip, sample_rate, lag);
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
                Glide::at(strip.gain()),
            ),
            scale: (
                Driven::new(sound, MixerTarget::GainScale(at), 1.0),
                Glide::at(1.0),
            ),
            pan: (
                Driven::new(sound, param(StripParam::Pan), strip.pan()),
                Pan::new(strip.pan()),
            ),
            modulation,
            sends: Box::default(),
            output: None,
            held: None,
            open: true,
        }
    }

    /// The master of `sound`, which lets sound out when `open`.
    pub fn master(sound: &Sound, open: bool, sample_rate: f64) -> Self {
        let strip = sound.mixer().master();
        Self {
            open,
            ..Self::new(sound, StripRef::Master, strip, sample_rate)
        }
    }

    /// A rack of `sound`. `heard` says what of it is heard, and `place` where a
    /// strip is among the strips.
    pub fn rack(
        sound: &Sound,
        rack: &Rack,
        heard: &Heard,
        place: impl Fn(StripRef) -> Option<usize>,
        sample_rate: f64,
    ) -> Self {
        let id = rack.id();
        let way = |to: StripRef| {
            Some(Way {
                to: place(to)?,
                carried: heard.carries(id, to),
                wait: 0,
            })
        };
        let sent = |send: &RackSend| {
            let target = send.target();
            let level = MixerParam::Send { rack: id, target };
            Some(Sent {
                way: way(StripRef::Rack(target))?,
                target,
                level: Driven::new(sound, level, send.amount()),
                amount: Glide::at(send.amount()),
            })
        };
        let voices = |slot| Voices {
            slot,
            heard: heard.plays(id),
            wait: 0,
            held: None,
        };
        Self {
            voices: rack.instrument().and(sound.slot_of(id)).map(voices),
            sends: rack.sends().iter().filter_map(sent).collect(),
            output: way(rack.output()),
            ..Self::new(sound, rack.strip_ref(), rack.strip(), sample_rate)
        }
    }

    /// The slot of the voices that play into it, when its rack has an instrument.
    pub fn slot(&self) -> Option<Slot> {
        self.voices.as_ref().map(|voices| voices.slot)
    }

    /// How many frames late its chain gives out what goes in.
    pub fn latency(&self) -> usize {
        self.chain.iter().map(Insert::latency).sum()
    }

    /// The strips it feeds, each by its place.
    pub fn feeds(&self) -> impl Iterator<Item = usize> + '_ {
        let sends = self.sends.iter().map(|sent| &sent.way);
        self.output.iter().chain(sends).map(|way| way.to)
    }

    /// Has everything here wait for what is later than it. `arrives` says how late
    /// sound reaches each strip, and `leaves` how late it leaves this one.
    pub fn align(&mut self, at: usize, arrives: &[usize], leaves: usize) {
        let arrives_here = arrives.get(at).copied().unwrap_or(0);
        self.modulation.align(arrives_here);
        if let Some(voices) = &mut self.voices {
            voices.wait = arrives_here;
            voices.held = Held::new(arrives_here);
        }
        let sends = self.sends.iter_mut().map(|sent| &mut sent.way);
        let mut longest = 0;
        for way in self.output.iter_mut().chain(sends) {
            let there = arrives.get(way.to).copied().unwrap_or(leaves);
            way.wait = there.saturating_sub(leaves);
            longest = longest.max(way.wait);
        }
        self.held = Held::new(longest);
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
    pub fn frames_before_due(&self, most: u32) -> u32 {
        self.modulation.frames_before_due(most)
    }

    /// Sends every level to where it stands at this moment.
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
        let strip = |param| modulation.pushed(ModTarget::Strip { param });
        let spec = StripParam::Gain.spec();
        (gain.1).send(gain.0.value(reading, strip(StripParam::Gain), spec));
        let spec = StripParam::Pan.spec();
        (pan.1.at).send(pan.0.value(reading, strip(StripParam::Pan), spec));
        scale.1.send(scale.0.share(reading));
        for sent in sends.iter_mut() {
            let pushed = modulation.pushed(ModTarget::Send {
                target: sent.target,
            });
            let amount = sent.level.value(reading, pushed, &RackSend::LEVEL);
            sent.amount.send(amount);
        }
        if pass.fresh {
            self.land();
        }
    }

    /// Has every level arrive where it was sent.
    fn land(&mut self) {
        self.gain.1.land();
        self.scale.1.land();
        self.pan.1.land();
        for sent in self.sends.iter_mut() {
            sent.amount.land();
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
        let played = played.unwrap_or(&silence[..frames]);
        let into = self.gathered.open(frames);
        for (frame, into) in into.iter_mut().enumerate() {
            let [left, right] =
                sanitize_frame(waited(voices.held.as_ref(), played, frame, voices.wait));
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
        self.modulation.follow(&pass.moment.reading);
        self.aim(pass);
        for insert in self.chain.iter_mut() {
            let device = insert.id();
            let pushed = |param| self.modulation.pushed(ModTarget::Effect { device, param });
            insert.settle(&pass.moment, pushed);
        }
        self.gather_voices(pass);
        self.modulation.run(frames, pass.moment.bpm);
        if self.is_asleep() {
            for insert in self.chain.iter_mut() {
                insert.pass_silence(frames);
            }
            self.land();
            return false;
        }
        let sound = &mut sound[..frames];
        if std::mem::take(&mut self.gathered.fed) {
            sound.copy_from_slice(&self.gathered.sound[..frames]);
        } else {
            sound.fill([0.0; 2]);
        }
        for insert in self.chain.iter_mut() {
            insert.process(sound);
        }
        for (frame, sound) in sound.iter_mut().enumerate() {
            let gain = self.gain.1.step(pass.glide);
            let scale = self.scale.1.step(pass.glide);
            let pressed = pressed.map_or(1.0, |levels| levels[frame]);
            *sound = sanitize_frame(apply_fader_gain(*sound, gain, scale, pressed));
        }
        true
    }

    /// Passes a block that has been through its fader on into the strips it feeds,
    /// which are `onward`, the first of them at the place `first`.
    pub fn pass_on(
        &mut self,
        pass: &Pass<'_>,
        sound: &Frames,
        onward: &mut [Channel],
        first: usize,
    ) {
        let sound = &sound[..pass.frames];
        let held = self.held.as_ref();
        for sent in self.sends.iter_mut() {
            let to = onward.get_mut(sent.way.to.wrapping_sub(first));
            let (Some(to), true) = (to, sent.way.carried) else {
                sent.amount.land();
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
        let to = output.and_then(|way| Some((way, onward.get_mut(way.to.wrapping_sub(first))?)));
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
            None => self.pan.1.land(),
        }
        if let Some(held) = &mut self.held {
            held.keep(sound);
        }
    }

    /// Lets a block that has been through the master's fader out, when the master
    /// is open and `sounding`; silence otherwise.
    pub fn leave(&mut self, pass: &Pass<'_>, sounding: bool, sound: &Frames, out: &mut [[f32; 2]]) {
        if !(sounding && self.open) {
            self.pan.1.land();
            out.fill([0.0; 2]);
            return;
        }
        for (out, sound) in out.iter_mut().zip(sound) {
            let [left, right] = self.pan.1.step(pass.glide);
            *out = [sound[0] * left, sound[1] * right];
        }
    }
}
