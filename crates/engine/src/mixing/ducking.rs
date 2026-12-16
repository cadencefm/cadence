//! Ducking: the notes of a lane pressing a strip's level down, which then recovers.

use super::value::{Awaited, WAITING};
use cadence_dsp::gain::duck_recovery_gain;
use cadence_dsp::rate::AUDIO_SUB_BLOCK_FRAMES;
use cadence_dsp::smooth::{Smoother, PRESS_MS};
use cadence_id::LaneId;
use cadence_sound::mixer::{Duck, StripRef};

/// The level of each frame of a block for every strip, as ducks press it.
pub(super) struct Pressed {
    levels: Box<[[f32; AUDIO_SUB_BLOCK_FRAMES]]>,
    /// The strips a duck presses in this block, each a bit by its place.
    pressed: u32,
}

impl Pressed {
    fn new(strips: usize) -> Self {
        Self {
            levels: vec![[1.0; AUDIO_SUB_BLOCK_FRAMES]; strips].into_boxed_slice(),
            pressed: 0,
        }
    }

    /// The levels of a strip for this block, when a duck presses it.
    pub fn of(&self, strip: usize) -> Option<&[f32; AUDIO_SUB_BLOCK_FRAMES]> {
        let levels = self.levels.get(strip)?;
        (self.pressed & (1 << strip) != 0).then_some(levels)
    }

    /// The levels of a strip to press further, all the way up when nothing has
    /// pressed it yet in this block.
    fn press(&mut self, strip: usize) -> Option<&mut [f32; AUDIO_SUB_BLOCK_FRAMES]> {
        let levels = self.levels.get_mut(strip)?;
        if self.pressed & (1 << strip) == 0 {
            levels.fill(1.0);
            self.pressed |= 1 << strip;
        }
        Some(levels)
    }
}

/// One duck, running.
struct Running {
    lane: LaneId,
    /// The strip it presses, by identity, for matching across live score swaps.
    target: StripRef,
    /// The strip it presses, by its place among the strips.
    strip: usize,
    depth: f32,
    recovery: f64,
    /// The notes whose press is still to take hold, each as many frames after the
    /// note as its sound takes to reach the strip's fader.
    coming: Awaited<(), WAITING>,
    /// How many frames ago the last press took hold.
    since: f64,
    /// Its level, following its curve.
    level: Smoother,
}

impl Running {
    /// Whether nothing is coming and it has come all the way back up.
    fn is_at_rest(&self) -> bool {
        self.coming.is_empty() && self.since >= self.recovery && self.level.current() == 1.0
    }
}

/// Every duck of a sound.
pub(super) struct Ducking {
    ducks: Box<[Running]>,
    pressed: Pressed,
}

impl Ducking {
    /// The ducks of a mixer over `strips` strips. `placed` says where the strip a
    /// duck presses is among them and how late sound reaches its fader.
    pub fn new(
        ducks: &[Duck],
        strips: usize,
        sample_rate: f64,
        placed: impl Fn(&Duck) -> Option<(usize, u32)>,
    ) -> Self {
        let running = |duck: &Duck| {
            let (strip, late) = placed(duck)?;
            Some(Running {
                lane: duck.source_lane(),
                target: duck.target(),
                strip,
                depth: duck.depth(),
                recovery: f64::from(duck.recovery_ms()) * 0.001 * sample_rate,
                coming: Awaited::new(late),
                since: f64::INFINITY,
                level: Smoother::new(1.0, PRESS_MS, sample_rate),
            })
        };
        Self {
            ducks: ducks.iter().filter_map(running).collect(),
            pressed: Pressed::new(strips),
        }
    }

    /// Whether any duck listens for notes.
    pub fn hears_notes(&self) -> bool {
        !self.ducks.is_empty()
    }

    /// Carries active duck recovery curves across a live score swap for ducks keeping the
    /// same source lane and target strip.
    pub fn inherit_from(&mut self, previous: &Self) {
        for duck in &mut self.ducks {
            let matched = previous
                .ducks
                .iter()
                .find(|prev| prev.lane == duck.lane && prev.target == duck.target);
            if let Some(prev) = matched {
                duck.since = prev.since;
                duck.level = prev.level;
                if duck.coming.after() == prev.coming.after() {
                    duck.coming = prev.coming;
                }
            }
        }
    }

    /// A note on `lane` presses what ducks under it.
    pub fn strike(&mut self, lane: LaneId) {
        for duck in self.ducks.iter_mut().filter(|duck| duck.lane == lane) {
            match duck.coming.after() {
                0 => duck.since = 0.0,
                _ => duck.coming.put(()),
            }
        }
    }

    /// Works out the level of every pressed strip for the next `frames` frames.
    pub fn run(&mut self, frames: usize) -> &Pressed {
        self.pressed.pressed = 0;
        let frames = frames.min(AUDIO_SUB_BLOCK_FRAMES);
        for duck in &mut self.ducks {
            if duck.is_at_rest() {
                duck.since += frames as f64;
                continue;
            }
            // The frames of this block on which a press takes hold: at most as many
            // as can be coming.
            let mut lands = [u32::MAX; WAITING];
            let mut landing = 0;
            duck.coming.pass(frames as u32, |frame, ()| {
                if let Some(land) = lands.get_mut(landing) {
                    *land = frame;
                    landing += 1;
                }
            });
            let Some(levels) = self.pressed.press(duck.strip) else {
                continue;
            };
            for (frame, level) in levels.iter_mut().enumerate().take(frames) {
                if lands.contains(&(frame as u32)) {
                    duck.since = 0.0;
                }
                let curve = duck_recovery_gain(duck.depth, duck.since, duck.recovery);
                duck.level.set_target(f64::from(curve));
                let pressed = duck.level.next() as f32;
                duck.since += 1.0;
                *level *= pressed;
            }
        }
        &self.pressed
    }
}
