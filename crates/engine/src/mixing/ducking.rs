//! Ducking: the notes of a lane pressing a strip's level down, which then recovers.

use super::value::Awaited;
use cadence_dsp::gain::duck_recovery_gain;
use cadence_dsp::rate::AUDIO_SUB_BLOCK_FRAMES;
use cadence_dsp::smooth::{one_pole_coeff_ms, smooth_step};
use cadence_id::LaneId;
use cadence_sound::mixer::Duck;

/// How quickly a duck's level follows its curve, which keeps the press itself from
/// clicking.
const FOLLOW_MS: f32 = 1.0;
/// How long after a duck has recovered it is still followed before it is left at rest.
const SETTLE_SECONDS: f64 = 0.01;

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
    /// The strip it presses, by its place among the strips.
    strip: usize,
    depth: f32,
    recovery: f64,
    /// How many frames after a note its press takes hold, which is how late the
    /// note's sound reaches the strip's fader.
    late: u32,
    /// The notes whose press is still to take hold.
    coming: Awaited<(), 4>,
    /// How many frames ago the last press took hold.
    since: f64,
    level: f32,
}

impl Running {
    fn is_at_rest(&self, settle: f64) -> bool {
        self.coming.is_empty() && self.level == 1.0 && self.since > self.recovery + settle
    }
}

/// Every duck of a sound.
pub(super) struct Ducking {
    ducks: Box<[Running]>,
    pressed: Pressed,
    follow: f32,
    settle: f64,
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
                strip,
                depth: duck.depth(),
                recovery: (f64::from(duck.recovery_ms()) * 0.001 * sample_rate).max(1.0),
                late,
                coming: Awaited::new(),
                since: f64::INFINITY,
                level: 1.0,
            })
        };
        Self {
            ducks: ducks.iter().filter_map(running).collect(),
            pressed: Pressed::new(strips),
            follow: one_pole_coeff_ms(FOLLOW_MS, sample_rate) as f32,
            settle: SETTLE_SECONDS * sample_rate,
        }
    }

    /// Whether any duck listens for notes.
    pub fn hears_notes(&self) -> bool {
        !self.ducks.is_empty()
    }

    /// A note on `lane` presses what ducks under it.
    pub fn strike(&mut self, lane: LaneId) {
        for duck in self.ducks.iter_mut().filter(|duck| duck.lane == lane) {
            match duck.late {
                0 => duck.since = 0.0,
                late => duck.coming.put(late, ()),
            }
        }
    }

    /// Works out the level of every pressed strip for the next `frames` frames.
    pub fn run(&mut self, frames: usize) -> &Pressed {
        self.pressed.pressed = 0;
        let frames = frames.min(AUDIO_SUB_BLOCK_FRAMES);
        for duck in &mut self.ducks {
            if duck.is_at_rest(self.settle) {
                duck.since += frames as f64;
                continue;
            }
            // The frames of this block on which a press takes hold: at most as many
            // as can be coming.
            let mut lands = [u32::MAX; 4];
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
                smooth_step(&mut duck.level, curve, self.follow);
                if duck.since > duck.recovery + self.settle {
                    duck.level = 1.0;
                }
                duck.since += 1.0;
                *level *= duck.level;
            }
        }
        &self.pressed
    }
}
