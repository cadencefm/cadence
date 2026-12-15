//! What moves a strip's settings by itself: its modulators as they run, and the
//! links from them.

use super::value::{Driven, Reading};
use cadence_dsp::env::ModularEnv;
use cadence_dsp::finite::sanitize_unit;
use cadence_dsp::noise::{fold_seed, mix_seed, XorShift32};
use cadence_dsp::osc::PhaseClock;
use cadence_dsp::tempo::Bpm;
use cadence_id::LaneId;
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

/// One modulator, running.
struct Running {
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
    fn new(sound: &Sound, strip: StripRef, modulator: &Modulator, sample_rate: f64) -> Self {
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

    fn strike(&mut self, strike: &Strike, sample_rate: f64) {
        let meant = match self.trigger_lane {
            Some(lane) => strike.lane == Some(lane),
            None => strike.through,
        };
        if !meant || self.bypassed {
            return;
        }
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
    /// Which of the strip's modulators it runs from, by its place among them.
    from: usize,
    target: ModTarget,
    depth: Driven,
    /// How far it moves its target at the modulator's full swing, now.
    amount: f32,
}

/// The modulators of one strip and what they move.
pub(super) struct Modulation {
    modulators: Box<[Running]>,
    links: Box<[Link]>,
    sample_rate: f64,
}

impl Modulation {
    /// The modulators and links of `strip` as `sound` has them, at rest.
    pub fn new(sound: &Sound, at: StripRef, strip: &Strip, sample_rate: f64) -> Self {
        let running = |modulator| Running::new(sound, at, modulator, sample_rate);
        let link = |link: &ModLink| {
            let from = |modulator: &Modulator| modulator.id() == link.from_mod();
            let from = strip.modulators().iter().position(from)?;
            let depth = MixerParam::ModLink {
                strip: at,
                link: link.id(),
            };
            Some(Link {
                from,
                target: link.target(),
                depth: Driven::new(sound, depth, link.amount()),
                amount: link.amount(),
            })
        };
        Self {
            modulators: strip.modulators().iter().map(running).collect(),
            links: strip.links().iter().filter_map(link).collect(),
            sample_rate,
        }
    }

    /// Whether anything here is started by notes.
    pub fn hears_notes(&self) -> bool {
        !self.modulators.is_empty()
    }

    /// Whether a link here reaches `target`.
    pub fn reaches(&self, target: ModTarget) -> bool {
        self.links.iter().any(|link| link.target == target)
    }

    /// Has the modulators' settings and the links' depths follow their lanes.
    pub fn follow(&mut self, reading: &Reading<'_>) {
        for modulator in &mut self.modulators {
            modulator.follow(reading);
        }
        for link in &mut self.links {
            link.amount = link.depth.value(reading, 0.0, &ModLink::DEPTH);
        }
    }

    /// How far `target` is pushed along its dial now.
    pub fn pushed(&self, target: ModTarget) -> f32 {
        let mut pushed = 0.0_f32;
        for link in self.links.iter().filter(|link| link.target == target) {
            if let Some(modulator) = self.modulators.get(link.from) {
                let by = modulator.out * link.amount;
                if by.is_finite() {
                    pushed += by;
                }
            }
        }
        pushed
    }

    /// Starts what a note starts.
    pub fn strike(&mut self, strike: &Strike) {
        for modulator in &mut self.modulators {
            modulator.strike(strike, self.sample_rate);
        }
    }

    /// Runs the modulators on by `frames` frames.
    pub fn run(&mut self, frames: usize, bpm: Bpm) {
        for modulator in &mut self.modulators {
            modulator.run(frames, self.sample_rate, bpm);
        }
    }
}
