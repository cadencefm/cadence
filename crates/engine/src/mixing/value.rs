//! A setting of the mixer as it stands at one moment: where it rests, where a lane
//! has it, and how far modulation pushes it from there.

use cadence_dsp::finite::sanitize_unit;
use cadence_dsp::smooth::smooth_step;
use cadence_notation::spec::Spec;
use cadence_playback::sound::{MixerTarget, Sound};
use std::num::NonZeroUsize;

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

/// How many notes a modulator or a duck can be waiting to hear at once: one more pushes
/// out the first.
pub(super) const WAITING: usize = 4;

/// What is to happen a fixed number of frames after it is put: a few at once, each in
/// the order it was put, the first giving way to one more.
#[derive(Clone, Copy, Debug)]
pub(super) struct Awaited<T: Copy, const N: usize> {
    /// How many frames after it is put each happens.
    after: u32,
    /// In the order they were put, from the first: what is to happen, and how many
    /// frames are left before it does.
    due: [Option<(u32, T)>; N],
}

impl<T: Copy, const N: usize> Awaited<T, N> {
    /// Nothing waiting, and each thing put to happen `after` frames on.
    pub const fn new(after: u32) -> Self {
        Self {
            after,
            due: [None; N],
        }
    }

    /// How many frames after it is put each happens.
    pub const fn after(&self) -> u32 {
        self.after
    }

    pub fn is_empty(&self) -> bool {
        self.due.iter().all(Option::is_none)
    }

    /// Has `what` happen as many frames from now as each waits, after everything
    /// already waiting. When as many wait as it holds, the first put gives way.
    pub fn put(&mut self, what: T) {
        if self.due.iter().all(Option::is_some) {
            self.shift(1);
        }
        if let Some(free) = self.due.iter_mut().find(|held| held.is_none()) {
            *free = Some((self.after, what));
        }
    }

    /// Lets go of the first `by` waiting, and moves the rest up.
    fn shift(&mut self, by: usize) {
        let was = self.due;
        for (at, held) in self.due.iter_mut().enumerate() {
            *held = at
                .checked_add(by)
                .and_then(|from| was.get(from))
                .copied()
                .flatten();
        }
    }

    /// How many frames can pass, `most` at most, before something falls due within
    /// them: what falls due now is not within them.
    pub fn frames_before_due(&self, most: NonZeroUsize) -> NonZeroUsize {
        let left = self.due.iter().flatten().map(|&(left, _)| left);
        let left = left.filter_map(|left| NonZeroUsize::new(usize::try_from(left).ok()?));
        left.fold(most, NonZeroUsize::min)
    }

    /// Lets `frames` frames pass, and hands to `happen`, in the order they were put,
    /// whatever falls due within them with the frame it falls on. As each waits as
    /// long, what falls due is what was put first.
    pub fn pass(&mut self, frames: u32, mut happen: impl FnMut(u32, T)) {
        let mut happened = 0;
        for (at, held) in self.due.iter_mut().enumerate() {
            let Some((left, what)) = *held else {
                break;
            };
            if left < frames && at == happened {
                happen(left, what);
                happened += 1;
            } else {
                *held = Some((left.saturating_sub(frames), what));
            }
        }
        self.shift(happened);
    }
}
