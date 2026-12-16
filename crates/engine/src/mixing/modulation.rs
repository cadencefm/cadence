//! What moves a strip's settings by itself: its modulators as they run, and the
//! links from them.
//!
//! A modulator hears a note when the note does something to it, which an envelope's
//! always does and an LFO's does only when the LFO starts its cycle again with each
//! note. It hears it when the note's sound reaches what the modulator moves. A
//! modulator that moves things the sound reaches at different times runs once for
//! each.
//!
//! What a modulator gives is read on the frames the lanes are read on, which the
//! transport's steps alone set, and on the frame it hears a note; so where a note
//! falls moves nothing a modulator gives but that modulator's own.

use super::value::{Awaited, Driven, Reading, WAITING};
use cadence_dsp::env::ModularEnv;
use cadence_dsp::finite::sanitize_unit;
use cadence_dsp::noise::{fold_seed, mix_seed, XorShift32};
use cadence_dsp::osc::PhaseClock;
use cadence_dsp::tempo::Bpm;
use cadence_id::{LaneId, ModulatorId};
use cadence_playback::sound::Sound;
use cadence_sound::instrument::ModuleParam;
use cadence_sound::mixer::{MixerParam, ModKind, ModLink, ModTarget, Modulator, Strip, StripRef};
use std::num::NonZeroUsize;

/// A note as a strip's modulators hear it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Strike {
    /// The lane the note was written on, when it comes from one.
    pub lane: Option<LaneId>,
    /// Whether the note's rack leads into this strip.
    pub through: bool,
    /// How long the note is held, in frames, or `None` for a key held by hand until
    /// explicitly released.
    pub gate: Option<u32>,
}

/// An event waiting on a modulator's latency alignment queue.
#[derive(Clone, Copy, Debug)]
enum Event {
    Strike(Strike),
    Release,
}

/// How an envelope modulator's current note gate is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HeldGate {
    /// No active note gate.
    Idle,
    /// Timed score note with so many frames left before release.
    Timed(u32),
    /// Hand-held key released only by an explicit release call.
    Key,
}

/// One parameter of a modulator that a lane moves.
struct Moved {
    param: ModuleParam,
    driven: Driven,
}

/// One modulator, running for what it moves at one place in its strip.
struct Running {
    id: ModulatorId,
    /// The notes and releases still to be heard, each as many frames after it is struck
    /// as its sound takes to reach what this moves.
    coming: Awaited<Event, WAITING>,
    /// Its settings as written, and as its lanes have them now.
    rest: ModKind,
    kind: ModKind,
    moved: Box<[Moved]>,
    bypassed: bool,
    /// The lane whose notes start it. With none, every note that sounds through its
    /// strip does.
    trigger_lane: Option<LaneId>,
    clock: PhaseClock,
    /// What a stepped random LFO holds until its next cycle.
    rng: XorShift32,
    held: f64,
    env: ModularEnv,
    /// How the note that started the envelope is held.
    gate: HeldGate,
    level: f32,
    /// What it gives now: an LFO from -1 to 1 or from 0 to 1, an envelope from 0 to 1.
    out: f32,
    /// What it gave when it was last read.
    read: f32,
}

impl Running {
    fn new(
        sound: &Sound,
        strip: StripRef,
        modulator: &Modulator,
        after: u32,
        sample_rate: f64,
    ) -> Self {
        let rest = *modulator.kind();
        let id = modulator.id();
        let driven = |param: ModuleParam| {
            let at = MixerParam::Modulator {
                strip,
                modulator: id,
                param,
            };
            let driven = Driven::new(sound, at, rest.param(param)?);
            driven.is_driven().then_some(Moved { param, driven })
        };
        let from = strip.rack().map_or(0, |rack| fold_seed(rack.get()));
        let mut rng = XorShift32::new(mix_seed(from, u32::from(id.get())));
        let held = rng.next_bipolar_f64();
        let env = match rest {
            ModKind::Env(env) => env.to_dsp_params(),
            ModKind::Lfo(_) => Default::default(),
        };
        let mut running = Self {
            id,
            coming: Awaited::new(after),
            rest,
            kind: rest,
            moved: rest.params().iter().copied().filter_map(driven).collect(),
            bypassed: modulator.bypassed(),
            trigger_lane: modulator.trigger_lane(),
            clock: PhaseClock::default(),
            rng,
            held,
            env: ModularEnv::new_idle(sample_rate, env),
            gate: HeldGate::Idle,
            level: 0.0,
            out: 0.0,
            read: 0.0,
        };
        running.sound();
        running.read = running.out;
        running
    }

    /// Works out what it gives from where it has run to.
    fn sound(&mut self) {
        self.out = match (self.bypassed, self.kind) {
            (true, _) => 0.0,
            (false, ModKind::Lfo(lfo)) => lfo.eval_sample(self.clock.phase(), self.held) as f32,
            (false, ModKind::Env(_)) => self.level,
        };
    }

    /// Has its settings follow their lanes.
    fn follow(&mut self, reading: &Reading<'_>) {
        if self.moved.is_empty() {
            return;
        }
        let mut kind = self.rest;
        for moved in &self.moved {
            let Some(spec) = kind.spec(moved.param) else {
                continue;
            };
            if let Some(position) = moved.driven.position(reading, 0.0, &spec) {
                kind.set_position(moved.param, position);
            }
        }
        self.kind = kind;
        self.sound();
    }

    /// Whether it listens for a note, and the note does something to it as it now
    /// is: an envelope starts again with every note it listens for, and an LFO only
    /// when it starts its cycle again with each.
    fn hears(&self, strike: &Strike) -> bool {
        let meant = match self.trigger_lane {
            Some(lane) => strike.lane == Some(lane),
            None => strike.through,
        };
        let moved = match self.kind {
            ModKind::Env(_) => true,
            ModKind::Lfo(lfo) => lfo.retrigger,
        };
        meant && moved && !self.bypassed
    }

    fn strike(&mut self, strike: &Strike, sample_rate: f64) {
        match self.kind {
            ModKind::Env(env) => {
                self.env.retrigger(sample_rate, env.to_dsp_params());
                self.gate = match strike.gate {
                    Some(frames) => HeldGate::Timed(frames.max(1)),
                    None => HeldGate::Key,
                };
                // One frame at once, so that an envelope with no attack already
                // stands open for the block the note sounds in.
                self.level = sanitize_unit(self.env.next(env.sustain) as f32);
            }
            ModKind::Lfo(lfo) if lfo.retrigger => self.clock = PhaseClock::default(),
            ModKind::Lfo(_) => {}
        }
        self.sound();
        self.read = self.out;
    }

    fn hears_release(&self, through: bool) -> bool {
        self.trigger_lane.is_none()
            && through
            && matches!(self.kind, ModKind::Env(_))
            && !self.bypassed
    }

    fn release(&mut self) {
        if matches!(self.kind, ModKind::Env(_)) && self.gate == HeldGate::Key {
            self.env.release();
            self.gate = HeldGate::Idle;
        }
    }

    /// Immediately releases any active hand-held envelope gate and cancels any queued
    /// hand-held strikes/releases waiting on lookahead latency, leaving timed score
    /// strikes intact.
    fn release_immediate(&mut self) {
        if matches!(self.kind, ModKind::Env(_)) {
            self.coming.retain(|event| match event {
                Event::Strike(strike) => strike.gate.is_some(),
                Event::Release => false,
            });
            self.release();
        }
    }

    fn inherit_from(&mut self, previous: &Self) {
        self.clock = previous.clock;
        self.rng = previous.rng;
        self.held = previous.held;
        self.env = previous.env;
        self.gate = previous.gate;
        self.level = previous.level;
        if self.coming.after() == previous.coming.after() {
            self.coming = previous.coming;
        }
        self.sound();
        self.read = previous.read;
    }

    fn run(&mut self, frames: usize, sample_rate: f64, bpm: Bpm) {
        match self.kind {
            ModKind::Lfo(lfo) => {
                let cycles = self
                    .clock
                    .advance(frames, lfo.effective_hz(bpm), sample_rate);
                for _ in 0..cycles {
                    self.held = self.rng.next_bipolar_f64();
                }
            }
            ModKind::Env(env) => {
                let mut level = f64::from(self.level);
                for _ in 0..frames {
                    if let HeldGate::Timed(left) = &mut self.gate {
                        if *left > 0 {
                            *left -= 1;
                            if *left == 0 {
                                self.env.release();
                                self.gate = HeldGate::Idle;
                            }
                        }
                    }
                    level = self.env.next(env.sustain);
                }
                self.level = sanitize_unit(level as f32);
            }
        }
        self.sound();
    }
}

/// One modulator moving one thing.
struct Link {
    /// Which of the running modulators it runs from, by its place among them.
    from: usize,
    target: ModTarget,
    depth: Driven,
    /// How far it moves its target at the modulator's full swing, now.
    amount: f32,
}

/// The modulators of one strip and what they move.
pub(super) struct Modulation {
    /// Each modulator that moves anything, once for every place in the strip at
    /// which it does.
    running: Box<[Running]>,
    links: Box<[Link]>,
    sample_rate: f64,
}

impl Modulation {
    /// The modulators and links of `strip` as `sound` has them, at rest. `after`
    /// says how many frames after a note is struck its sound reaches what a link
    /// moves.
    pub fn new(
        sound: &Sound,
        at: StripRef,
        strip: &Strip,
        sample_rate: f64,
        after: impl Fn(ModTarget) -> usize,
    ) -> Self {
        let mut running: Vec<Running> = Vec::new();
        let mut links = Vec::new();
        for link in strip.links() {
            let Some(modulator) = strip.modulator(link.from_mod()) else {
                continue;
            };
            let after = u32::try_from(after(link.target())).unwrap_or(u32::MAX);
            let id = modulator.id();
            let same = |run: &Running| run.id == id && run.coming.after() == after;
            let from = running.iter().position(same);
            let from = from.unwrap_or_else(|| {
                running.push(Running::new(sound, at, modulator, after, sample_rate));
                running.len() - 1
            });
            let depth = MixerParam::ModLink {
                strip: at,
                link: link.id(),
            };
            links.push(Link {
                from,
                target: link.target(),
                depth: Driven::new(sound, depth, link.amount()),
                amount: link.amount(),
            });
        }
        Self {
            running: running.into_boxed_slice(),
            links: links.into_boxed_slice(),
            sample_rate,
        }
    }

    /// Whether anything here may hear a note.
    pub fn hears_notes(&self) -> bool {
        !self.running.is_empty()
    }

    /// Has the modulators' settings and the links' depths follow their lanes.
    pub fn follow(&mut self, reading: &Reading<'_>) {
        for running in &mut self.running {
            running.follow(reading);
        }
        for link in &mut self.links {
            link.amount = link.depth.value(reading, 0.0, &ModLink::DEPTH);
        }
    }

    /// Reads what every modulator gives now.
    pub fn read(&mut self) {
        for running in &mut self.running {
            running.read = running.out;
        }
    }

    /// Whether any modulation link of this strip targets `target`.
    pub fn targets(&self, target: ModTarget) -> bool {
        self.links.iter().any(|link| link.target == target)
    }

    /// How far `target` is pushed along its dial by what the modulators gave when
    /// they were last read.
    pub fn pushed(&self, target: ModTarget) -> f32 {
        let mut pushed = 0.0_f32;
        for link in self.links.iter().filter(|link| link.target == target) {
            if let Some(running) = self.running.get(link.from) {
                let by = running.read * link.amount;
                if by.is_finite() {
                    pushed += by;
                }
            }
        }
        pushed
    }

    /// Has every modulator that listens for a note hear it when its sound reaches
    /// what the modulator moves: at once, or so many frames on.
    pub fn strike(&mut self, strike: &Strike) {
        for running in &mut self.running {
            if !running.hears(strike) {
                continue;
            }
            match running.coming.after() {
                0 => running.strike(strike, self.sample_rate),
                _ => running.coming.put(Event::Strike(*strike)),
            }
        }
    }

    /// Releases every envelope modulator listening for hand-held notes through this
    /// strip when the release reaches what the modulator moves.
    pub fn release(&mut self, through: bool) {
        for running in &mut self.running {
            if !running.hears_release(through) {
                continue;
            }
            match running.coming.after() {
                0 => running.release(),
                _ => running.coming.put(Event::Release),
            }
        }
    }

    /// Immediately releases every hand-held envelope modulator and cancels any queued
    /// hand-held strikes waiting on lookahead latency.
    pub fn release_immediate(&mut self) {
        for running in &mut self.running {
            running.release_immediate();
        }
    }

    /// Carries running phase, envelope and RNG state across a live score swap for
    /// modulators keeping the same identity and kind.
    pub fn inherit_from(&mut self, previous: &Self) {
        for running in &mut self.running {
            let exact = previous.running.iter().find(|prev| {
                prev.id == running.id
                    && std::mem::discriminant(&prev.rest) == std::mem::discriminant(&running.rest)
                    && prev.coming.after() == running.coming.after()
            });
            let matched = exact.or_else(|| {
                previous.running.iter().find(|prev| {
                    prev.id == running.id
                        && std::mem::discriminant(&prev.rest)
                            == std::mem::discriminant(&running.rest)
                })
            });
            if let Some(prev) = matched {
                running.inherit_from(prev);
            }
        }
    }

    /// How many frames can pass, `most` at most, before a note waiting to be heard
    /// falls due within them.
    pub fn frames_before_due(&self, most: NonZeroUsize) -> NonZeroUsize {
        let running = self.running.iter();
        running.fold(most, |most, running| running.coming.frames_before_due(most))
    }

    /// Lets `frames` frames pass for the notes waiting to be heard: those that fall
    /// due within them are heard now, in the order they were struck.
    pub fn pass(&mut self, frames: usize) {
        let frames = u32::try_from(frames).unwrap_or(u32::MAX);
        for running in &mut self.running {
            let mut due = [None; WAITING];
            let mut count = 0;
            running.coming.pass(frames, |_, event| {
                if let Some(place) = due.get_mut(count) {
                    *place = Some(event);
                    count += 1;
                }
            });
            for event in due.iter().flatten() {
                match event {
                    Event::Strike(strike) => running.strike(strike, self.sample_rate),
                    Event::Release => running.release(),
                }
            }
        }
    }

    /// Runs the modulators on by `frames` frames.
    pub fn run(&mut self, frames: usize, bpm: Bpm) {
        for running in &mut self.running {
            running.run(frames, self.sample_rate, bpm);
        }
    }
}
