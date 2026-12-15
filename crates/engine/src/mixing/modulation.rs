//! What moves a strip's settings by itself: its modulators as they run, and the
//! links from them.
//!
//! A note is heard by a modulator when the note's sound reaches what the modulator
//! moves: an effect once it has come through the effects before it, the fader and
//! the sends once it has come through them all. A modulator that moves things the
//! sound reaches at different times runs once for each.

use super::value::{Awaited, Driven, Reading};
use cadence_dsp::env::ModularEnv;
use cadence_dsp::finite::sanitize_unit;
use cadence_dsp::noise::{fold_seed, mix_seed, XorShift32};
use cadence_dsp::osc::PhaseClock;
use cadence_dsp::tempo::Bpm;
use cadence_id::{LaneId, ModulatorId};
use cadence_playback::sound::Sound;
use cadence_sound::instrument::ModuleParam;
use cadence_sound::mixer::{MixerParam, ModKind, ModLink, ModTarget, Modulator, Strip, StripRef};

/// A note as a strip's modulators hear it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Strike {
    /// The lane the note was written on, when it comes from one.
    pub lane: Option<LaneId>,
    /// Whether the note's rack leads into this strip.
    pub through: bool,
    /// How long the note is held, in frames.
    pub gate: u32,
}

/// One parameter of a modulator that a lane moves.
struct Moved {
    param: ModuleParam,
    driven: Driven,
}

/// How many notes a modulator can be waiting to hear at once.
const COMING: usize = 4;

/// One modulator, running for what it moves at one place in its strip.
struct Running {
    id: ModulatorId,
    /// How many frames after the sound reaches the strip it reaches what this moves.
    lag: usize,
    /// How many frames after a note is struck it is heard here.
    after: u32,
    /// The notes still to be heard.
    coming: Awaited<Strike, COMING>,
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
    /// How many more frames the note that started the envelope is held.
    gate_left: u32,
    level: f32,
    /// What it gives now: an LFO from -1 to 1 or from 0 to 1, an envelope from 0 to 1.
    out: f32,
}

impl Running {
    fn new(
        sound: &Sound,
        strip: StripRef,
        modulator: &Modulator,
        lag: usize,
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
            lag,
            after: 0,
            coming: Awaited::new(),
            rest,
            kind: rest,
            moved: rest.params().iter().copied().filter_map(driven).collect(),
            bypassed: modulator.bypassed(),
            trigger_lane: modulator.trigger_lane(),
            clock: PhaseClock::default(),
            rng,
            held,
            env: ModularEnv::new_idle(sample_rate, env),
            gate_left: 0,
            level: 0.0,
            out: 0.0,
        };
        running.sound();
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

    /// Whether a note is one it listens for.
    fn hears(&self, strike: &Strike) -> bool {
        let meant = match self.trigger_lane {
            Some(lane) => strike.lane == Some(lane),
            None => strike.through,
        };
        meant && !self.bypassed
    }

    fn strike(&mut self, strike: &Strike, sample_rate: f64) {
        match self.kind {
            ModKind::Env(env) => {
                self.env.retrigger(sample_rate, env.to_dsp_params());
                self.gate_left = strike.gate.max(1);
                // One frame at once, so that an envelope with no attack already
                // stands open for the block the note sounds in.
                self.level = sanitize_unit(self.env.next(env.sustain) as f32);
            }
            ModKind::Lfo(lfo) if lfo.retrigger => self.clock = PhaseClock::default(),
            ModKind::Lfo(_) => {}
        }
        self.sound();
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
                    if self.gate_left > 0 {
                        self.gate_left -= 1;
                        if self.gate_left == 0 {
                            self.env.release();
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
    /// The modulators and links of `strip` as `sound` has them, at rest. `lag` says
    /// how many frames after the sound reaches the strip it reaches what a link
    /// moves.
    pub fn new(
        sound: &Sound,
        at: StripRef,
        strip: &Strip,
        sample_rate: f64,
        lag: impl Fn(ModTarget) -> usize,
    ) -> Self {
        let mut running: Vec<Running> = Vec::new();
        let mut links = Vec::new();
        for link in strip.links() {
            let Some(modulator) = strip.modulator(link.from_mod()) else {
                continue;
            };
            let (id, lag) = (modulator.id(), lag(link.target()));
            let same = |run: &Running| run.id == id && run.lag == lag;
            let from = running.iter().position(same);
            let from = from.unwrap_or_else(|| {
                running.push(Running::new(sound, at, modulator, lag, sample_rate));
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

    /// Has every modulator wait for what it moves, when the sound of a note reaches
    /// the strip `late` frames after the note is struck.
    pub fn align(&mut self, late: usize) {
        for running in &mut self.running {
            let after = late.saturating_add(running.lag);
            running.after = u32::try_from(after).unwrap_or(u32::MAX);
        }
    }

    /// Whether anything here is started by notes.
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

    /// How far `target` is pushed along its dial now.
    pub fn pushed(&self, target: ModTarget) -> f32 {
        let mut pushed = 0.0_f32;
        for link in self.links.iter().filter(|link| link.target == target) {
            if let Some(running) = self.running.get(link.from) {
                let by = running.out * link.amount;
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
            match running.after {
                0 => running.strike(strike, self.sample_rate),
                after => running.coming.put(after, *strike),
            }
        }
    }

    /// How many frames can pass, `most` at most, before a note waiting to be heard
    /// falls due within them.
    pub fn frames_before_due(&self, most: u32) -> u32 {
        let running = self.running.iter();
        running.fold(most, |most, running| running.coming.frames_before_due(most))
    }

    /// Lets `frames` frames pass for the notes waiting to be heard: those that fall
    /// due within them are heard now, in the order they fall due.
    pub fn pass(&mut self, frames: usize) {
        let frames = u32::try_from(frames).unwrap_or(u32::MAX);
        for running in &mut self.running {
            let mut due = [None; COMING];
            let mut count = 0;
            running.coming.pass(frames, |frame, strike| {
                if let Some(place) = due.get_mut(count) {
                    *place = Some((frame, count, strike));
                    count += 1;
                }
            });
            let due = &mut due[..count];
            due.sort_unstable_by_key(|held| held.map(|(frame, order, _)| (frame, order)));
            for (_, _, strike) in due.iter().flatten() {
                running.strike(strike, self.sample_rate);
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
