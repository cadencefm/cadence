//! A setting of the mixer as it stands at one moment: where it rests, where a lane
//! has it, and how far modulation pushes it from there.

use cadence_dsp::finite::sanitize_unit;
use cadence_dsp::smooth::smooth_step;
use cadence_notation::spec::Spec;
use cadence_playback::sound::{MixerTarget, Sound};

/// A sound and the place its lanes are read at.
#[derive(Clone, Copy)]
pub(super) struct Reading<'a> {
    pub sound: &'a Sound,
    /// Where the lanes are read, in steps.
    pub lanes: f64,
}

/// A setting something may move. It rests at a value, and a lane of the sound may say
/// where along its dial it is instead.
#[derive(Clone, Copy, Debug)]
pub(super) struct Driven {
    rest: f32,
    /// Which of the sound's mixer lanes moves it.
    lane: Option<u16>,
}

impl Driven {
    /// The setting `target` of `sound`, resting at `rest`.
    pub fn new(sound: &Sound, target: impl Into<MixerTarget>, rest: f32) -> Self {
        let target = target.into();
        let lane = sound.mixed().iter().position(|lane| lane.at == target);
        Self {
            rest,
            lane: lane.and_then(|lane| u16::try_from(lane).ok()),
        }
    }

    /// Whether a lane moves it.
    pub const fn is_driven(&self) -> bool {
        self.lane.is_some()
    }

    /// Where the lane has it along its dial, when one moves it.
    fn along(&self, reading: &Reading<'_>) -> Option<f32> {
        let lane = reading.sound.mixed().get(usize::from(self.lane?))?;
        Some(lane.moving.at(reading.lanes))
    }

    /// Where it stands along its dial, `pushed` from where its lane or its rest has
    /// it. Nothing when neither moves it, so that what rests is read as written.
    pub fn position(&self, reading: &Reading<'_>, pushed: f32, spec: &Spec<'_>) -> Option<f32> {
        let along = self.along(reading);
        if along.is_none() && pushed == 0.0 {
            return None;
        }
        let from = along.unwrap_or_else(|| spec.normalize(self.rest));
        Some(sanitize_unit(from + pushed))
    }

    /// Its value now: as written when nothing moves it, and otherwise what `spec`
    /// has at the place it stands.
    pub fn value(&self, reading: &Reading<'_>, pushed: f32, spec: &Spec<'_>) -> f32 {
        match self.position(reading, pushed, spec) {
            Some(position) => spec.denormalize(position),
            None => self.rest,
        }
    }

    /// Its value when it is a share from nothing to all, which the lane gives as it
    /// is.
    pub fn share(&self, reading: &Reading<'_>) -> f32 {
        self.along(reading).map_or(self.rest, sanitize_unit)
    }
}

/// A level that moves to where it is sent over a few milliseconds, so that a change
/// is not heard as a click.
#[derive(Clone, Copy, Debug)]
pub(super) struct Glide {
    now: f32,
    to: f32,
}

impl Glide {
    pub const fn at(value: f32) -> Self {
        Self {
            now: value,
            to: value,
        }
    }

    pub fn send(&mut self, to: f32) {
        self.to = to;
    }

    /// Moves a frame nearer and says where it is.
    #[inline]
    pub fn step(&mut self, coeff: f32) -> f32 {
        smooth_step(&mut self.now, self.to, coeff);
        self.now
    }

    pub fn is_settled(&self) -> bool {
        self.now == self.to
    }

    /// Arrives at once.
    pub fn land(&mut self) {
        self.now = self.to;
    }

    pub const fn now(&self) -> f32 {
        self.now
    }
}

/// What is to happen some frames from now: a few at once, the oldest giving way to
/// one more.
#[derive(Clone, Copy, Debug)]
pub(super) struct Awaited<T: Copy, const N: usize> {
    due: [Option<(u32, T)>; N],
}

impl<T: Copy, const N: usize> Awaited<T, N> {
    pub const fn new() -> Self {
        Self { due: [None; N] }
    }

    pub fn is_empty(&self) -> bool {
        self.due.iter().all(Option::is_none)
    }

    /// Has `what` happen `after` frames from now.
    pub fn put(&mut self, after: u32, what: T) {
        let free = self.due.iter().position(Option::is_none);
        let soonest = || {
            let frames = |held: &Option<(u32, T)>| held.map_or(0, |(after, _)| after);
            (0..N).min_by_key(|&at| frames(&self.due[at]))
        };
        if let Some(at) = free.or_else(soonest) {
            self.due[at] = Some((after, what));
        }
    }

    /// How many frames can pass, `most` at most, before something falls due within
    /// them: what falls due now is not within them.
    pub fn frames_before_due(&self, most: u32) -> u32 {
        let due = self.due.iter().flatten().map(|&(after, _)| after);
        due.filter(|&after| after > 0).fold(most, u32::min)
    }

    /// Lets `frames` frames pass, and hands to `happen` whatever falls due within
    /// them with the frame it falls on.
    pub fn pass(&mut self, frames: u32, mut happen: impl FnMut(u32, T)) {
        for held in &mut self.due {
            let Some((after, what)) = *held else {
                continue;
            };
            if after < frames {
                *held = None;
                happen(after, what);
            } else {
                *held = Some((after - frames, what));
            }
        }
    }
}
