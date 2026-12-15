//! Fades, the bypass every insert effect shares, and when a tail has gone quiet.

use crate::level::LIN_FLOOR;
use crate::smooth::Smoother;

/// Drum-kit choke exponential fade-out duration (`3.5 ms` to `-60 dB`).
pub const CHOKE_MS: f64 = 3.5;
/// Fast forced-release duration (`10.0 ms` to `-60 dB`) used for voice stop/steal cleanup.
pub const FAST_RELEASE_MS: f64 = 10.0;
/// Click-free insert effect bypass crossfade time constant (`1.5 ms`).
const BYPASS_FADE_MS: f32 = 1.5;

/// Tail silence floor (`-140 dB`, `1e-7`) for idling bypassed time-based effects and
/// quiet filter/resonator tail detectors.
pub const TAIL_SILENCE_FLOOR_F32: f32 = 1e-7;
/// Double-precision tail silence floor (`-140 dB`, `1e-7`).
pub const TAIL_SILENCE_FLOOR_F64: f64 = 1e-7;

/// Bypass crossfade settle cutoff (`-80 dB`, `1e-4`), snapping `bypass_wet` cleanly to `0.0`.
const BYPASS_SETTLE_EPS: f64 = 1e-4;

/// A share of something, from `0.0` to `1.0`, that glides to where it is set and is
/// there once what is left of the way is silence.
#[derive(Clone, Copy, Debug)]
pub struct Weight(Smoother);

impl Weight {
    /// Resting at `at`, and gliding with a time constant of `time_ms`.
    pub fn new(at: f64, time_ms: f32, sample_rate: f64) -> Self {
        Self(Smoother::new(at, time_ms, sample_rate))
    }

    /// Where it is.
    #[inline]
    pub fn current(&self) -> f64 {
        self.0.current()
    }

    /// Where it is going.
    #[inline]
    pub fn target(&self) -> f64 {
        self.0.target()
    }

    /// Whether it is where it is going.
    #[inline]
    pub fn is_settled(&self) -> bool {
        self.0.current() == self.0.target()
    }

    /// Glides to `to` from where it is.
    #[inline]
    pub fn set_target(&mut self, to: f64) {
        self.0.set_target(to);
    }

    /// Is at once at `at`, and going nowhere.
    #[inline]
    pub fn snap(&mut self, at: f64) {
        self.0.snap(at);
    }

    /// Is at once where it was going.
    #[inline]
    pub fn settle(&mut self) {
        self.0.snap(self.0.target());
    }

    /// Where it is for the next frame.
    #[inline]
    pub fn step(&mut self) -> f64 {
        let to = self.0.target();
        if (to - self.0.next()).abs() <= LIN_FLOOR {
            self.0.snap(to);
        }
        self.0.current()
    }

    /// Moves on by `frames` in which nothing is heard.
    #[inline]
    pub fn advance_silent(&mut self, frames: usize) {
        for _ in 0..frames {
            if self.is_settled() {
                break;
            }
            self.step();
        }
    }
}

/// Which of a set of things is in the path, and how one gives way to another without a
/// click: for a moment both are heard, the one arrived at rising as the one left falls.
///
/// A change asked for while one is under way turns back from where it has got to when
/// it is to the thing being left, and otherwise waits for the one under way to end, so
/// what is heard never jumps.
#[derive(Clone, Copy, Debug)]
pub struct Crossover<M> {
    left: M,
    reached: M,
    waiting: Option<M>,
    /// How much of `reached` is heard: all of it once the change has ended.
    share: Weight,
}

/// What is in the path for one frame of a [`Crossover`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Crossing<M> {
    /// One thing alone.
    One(M),
    /// Two together: `share` of `to`, from `0.0` to `1.0`, and the rest of `from`.
    Two { from: M, to: M, share: f64 },
}

impl<M: Copy + PartialEq> Crossover<M> {
    /// Resting at `at`, with changes that take `time_ms`.
    pub fn new(at: M, time_ms: f32, sample_rate: f64) -> Self {
        Self {
            left: at,
            reached: at,
            waiting: None,
            share: Weight::new(1.0, time_ms, sample_rate),
        }
    }

    /// What it rests at or is on its way to: the last thing asked for.
    #[inline]
    pub fn target(&self) -> M {
        self.waiting.unwrap_or(self.reached)
    }

    /// Whether one thing alone is in the path and nothing waits.
    #[inline]
    pub fn is_settled(&self) -> bool {
        self.waiting.is_none() && self.share.is_settled()
    }

    /// Asks for `to`.
    #[inline]
    pub fn set(&mut self, to: M) {
        if to == self.reached {
            self.waiting = None;
        } else if self.share.is_settled() {
            self.begin(to);
        } else if to == self.left {
            // Back the way it came, from as far as it has got.
            let rest = 1.0 - self.share.current();
            self.left = self.reached;
            self.reached = to;
            self.share.snap(rest);
            self.share.set_target(1.0);
            self.waiting = None;
        } else {
            self.waiting = Some(to);
        }
    }

    #[inline]
    fn begin(&mut self, to: M) {
        self.left = self.reached;
        self.reached = to;
        self.share.snap(0.0);
        self.share.set_target(1.0);
    }

    /// What is in the path for the next frame.
    #[inline]
    pub fn step(&mut self) -> Crossing<M> {
        if self.share.is_settled() {
            match self.waiting.take() {
                Some(to) => self.begin(to),
                None => return Crossing::One(self.reached),
            }
        }
        let share = self.share.step();
        if self.share.is_settled() && self.waiting.is_none() {
            return Crossing::One(self.reached);
        }
        Crossing::Two {
            from: self.left,
            to: self.reached,
            share,
        }
    }

    /// Is at once at the last thing asked for.
    #[inline]
    pub fn settle(&mut self) {
        self.reached = self.target();
        self.left = self.reached;
        self.waiting = None;
        self.share.snap(1.0);
    }

    /// Moves on by `frames` in which nothing is heard. A change that waits begins when
    /// the one under way has ended, at the end of the stretch at the earliest.
    #[inline]
    pub fn advance_silent(&mut self, frames: usize) {
        self.share.advance_silent(frames);
        if self.share.is_settled() {
            if let Some(to) = self.waiting.take() {
                self.begin(to);
            }
        }
    }
}

/// Smooth half-cosine (Hann) fade-in gain for normalized `progress ∈ [0.0, 1.0]`.
///
/// Maps `0.0 -> 0.0`, `0.5 -> 0.5`, and `1.0 -> 1.0` with zero slope at both endpoints.
/// Non-finite inputs return `0.0`.
#[inline]
pub fn hann_fade_in(progress: f32) -> f32 {
    if !progress.is_finite() {
        return 0.0;
    }
    let t = f64::from(progress.clamp(0.0, 1.0));
    (0.5 - 0.5 * (std::f64::consts::PI * t).cos()) as f32
}

/// Smooth half-cosine (Hann) fade-out gain for normalized `progress ∈ [0.0, 1.0]`.
///
/// Maps `0.0 -> 1.0`, `0.5 -> 0.5`, and `1.0 -> 0.0` with zero slope at both endpoints.
/// Non-finite inputs return `0.0`.
#[inline]
pub fn hann_fade_out(progress: f32) -> f32 {
    if !progress.is_finite() {
        return 0.0;
    }
    let t = f64::from(progress.clamp(0.0, 1.0));
    (0.5 * (1.0 + (std::f64::consts::PI * t).cos())) as f32
}

/// Per-frame state returned by [`BypassFader::step`] for unified click-free effect bypass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BypassStep {
    /// Effect is already idle and bypassed (`0%` DSP processing needed).
    Idle,
    /// Effect is bypassed and its crossfade has settled at `0.0`:
    /// instant-reset effects clear state and call [`BypassFader::mark_idle`] immediately,
    /// while tail-draining effects (`Delay`, `Reverb`) keep feeding silence until quiet
    /// and then call `mark_idle()`.
    SettledBypass,
    /// Effect is active or crossfading with smoothed wet weight in `(0.0, 1.0]`.
    Active(f64),
}

/// Shared click-free `1.5 ms` bypass crossfader and idle state machine composed by all
/// 8 native [`crate::effect::StereoEffect`] processors.
#[derive(Clone, Copy, Debug)]
pub struct BypassFader {
    wet: Smoother,
    was_active: bool,
}

impl BypassFader {
    #[inline]
    pub fn new(sample_rate: f64) -> Self {
        Self {
            wet: Smoother::new(1.0, BYPASS_FADE_MS, sample_rate),
            was_active: false,
        }
    }

    #[inline]
    pub fn reset(&mut self) {
        self.wet.snap(1.0);
        self.was_active = false;
    }

    #[inline]
    pub fn is_idle(&self) -> bool {
        !self.was_active
    }

    /// True when the bypass crossfade has fully settled for `bypassed` (either
    /// idle-bypassed or active at unity wet gain).
    #[inline]
    pub fn is_settled_for(&self, bypassed: bool) -> bool {
        if bypassed {
            !self.was_active
        } else {
            self.wet.current() == 1.0 && self.wet.target() == 1.0
        }
    }

    /// Transition cleanly to idle-bypassed state after resetting internal effect buffers.
    #[inline]
    pub fn mark_idle(&mut self) {
        self.wet.snap(0.0);
        self.was_active = false;
    }

    /// Fast block-level check for idle-bypassed state: snaps wet gain to `0.0` and
    /// returns `true` when `bypassed && !was_active` so callers can skip an entire block
    /// while preserving smooth `0.0 -> 1.0` un-bypass fade-in.
    #[inline]
    pub fn check_idle_bypass(&mut self, bypassed: bool) -> bool {
        if bypassed && !self.was_active {
            self.wet.snap(0.0);
            true
        } else {
            false
        }
    }

    /// Keep the idle/active bypass latch consistent across skipped silent frames.
    #[inline]
    pub fn advance_silent(&mut self, bypassed: bool) {
        if bypassed {
            if !self.was_active {
                self.wet.snap(0.0);
            }
        } else {
            self.was_active = true;
        }
    }

    /// Advance bypass state by one audio sample.
    #[inline]
    pub fn step(&mut self, bypassed: bool) -> BypassStep {
        if bypassed && !self.was_active {
            self.wet.snap(0.0);
            return BypassStep::Idle;
        }
        self.wet.set_target(if bypassed { 0.0 } else { 1.0 });
        let w = self.wet.next();
        if bypassed && w <= BYPASS_SETTLE_EPS {
            self.wet.snap(0.0);
            return BypassStep::SettledBypass;
        }
        self.was_active = true;
        BypassStep::Active(w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weight_is_where_it_is_going_once_what_is_left_of_the_way_is_silence() {
        let mut weight = Weight::new(0.0, 4.0, 48_000.0);
        assert!(weight.is_settled());
        weight.set_target(1.0);
        let (mut last, mut frames) = (0.0, 0_u32);
        while !weight.is_settled() {
            let at = weight.step();
            assert!(at > last && at <= 1.0, "{at} after {last}");
            // Until it is there, what is left can still be heard.
            assert!(at == 1.0 || 1.0 - at > LIN_FLOOR);
            last = at;
            frames += 1;
            assert!(frames < 48_000);
        }
        assert_eq!((weight.current(), weight.step()), (1.0, 1.0));
        // A glide that falls by a fixed share each frame is silence after fourteen of
        // its time constants, and takes twice that to run out of digits.
        let constant = 0.004 * 48_000.0;
        assert!(
            (f64::from(frames) / constant - 13.8).abs() < 0.5,
            "{frames}"
        );

        // Back the other way it takes as long, and in silence it moves as it does heard.
        weight.set_target(0.0);
        let mut silent = weight;
        silent.advance_silent(frames as usize - 1);
        assert!(!silent.is_settled());
        silent.advance_silent(1);
        assert_eq!((silent.is_settled(), silent.current()), (true, 0.0));
        for _ in 0..frames {
            weight.step();
        }
        assert_eq!(weight.current(), 0.0);

        weight.set_target(1.0);
        weight.step();
        weight.settle();
        assert_eq!((weight.is_settled(), weight.current()), (true, 1.0));
        weight.snap(0.25);
        assert_eq!((weight.target(), weight.current()), (0.25, 0.25));
    }

    /// How much of each of three things is heard in a frame.
    fn heard(crossing: Crossing<usize>) -> [f64; 3] {
        let mut heard = [0.0; 3];
        match crossing {
            Crossing::One(only) => heard[only] = 1.0,
            Crossing::Two { from, to, share } => {
                heard[from] = 1.0 - share;
                heard[to] += share;
            }
        }
        heard
    }

    /// Runs a crossover for `frames`, and gives the most that the share of any one
    /// thing moved in a frame.
    fn run(crossover: &mut Crossover<usize>, last: &mut [f64; 3], frames: usize) -> f64 {
        let mut most = 0.0_f64;
        for _ in 0..frames {
            let now = heard(crossover.step());
            assert!((now.iter().sum::<f64>() - 1.0).abs() < 1e-12, "{now:?}");
            for (was, is) in last.iter().zip(now) {
                most = most.max((was - is).abs());
            }
            *last = now;
        }
        most
    }

    #[test]
    fn a_crossover_moves_from_one_thing_to_another_a_little_each_frame() {
        let mut crossover = Crossover::new(0_usize, 3.0, 48_000.0);
        assert!(crossover.is_settled());
        assert_eq!(crossover.step(), Crossing::One(0));

        crossover.set(1);
        assert_eq!(crossover.target(), 1);
        assert!(!crossover.is_settled());
        let mut last = [1.0, 0.0, 0.0];
        let step = run(&mut crossover, &mut last, 1);
        assert!(step > 0.0 && step < 0.08, "{step}");
        assert!(run(&mut crossover, &mut last, 4_000) <= step);
        assert!(crossover.is_settled());
        assert_eq!(crossover.step(), Crossing::One(1));
        // Asking for where it is changes nothing.
        crossover.set(1);
        assert_eq!(crossover.step(), Crossing::One(1));
    }

    #[test]
    fn a_change_asked_for_during_another_never_makes_what_is_heard_jump() {
        let mut once = Crossover::new(0_usize, 3.0, 48_000.0);
        once.set(1);
        let step = run(&mut once, &mut [1.0, 0.0, 0.0], 4_000);

        // Back to what was being left: it turns round from where it has got to.
        let mut crossover = Crossover::new(0_usize, 3.0, 48_000.0);
        let mut last = [1.0, 0.0, 0.0];
        crossover.set(1);
        run(&mut crossover, &mut last, 70);
        let reached = last[1];
        assert!(reached > 0.2 && reached < 0.8, "{reached}");
        crossover.set(0);
        assert_eq!(crossover.target(), 0);
        assert!(run(&mut crossover, &mut last, 1) <= step);
        assert!(last[1] < reached && last[1] > reached - step);
        assert!(run(&mut crossover, &mut last, 4_000) <= step);
        assert_eq!(last, [1.0, 0.0, 0.0]);

        // On to a third: the change under way ends first.
        crossover.set(1);
        run(&mut crossover, &mut last, 70);
        let reached = last[1];
        crossover.set(2);
        assert_eq!(crossover.target(), 2);
        assert!(run(&mut crossover, &mut last, 1) <= step);
        assert!(last[1] > reached && last[2] == 0.0, "{last:?}");
        assert!(run(&mut crossover, &mut last, 8_000) <= step);
        assert_eq!(last, [0.0, 0.0, 1.0]);

        // However many are asked for on the way, nothing jumps, and it comes to rest at
        // the last of them.
        for to in [0, 1, 2, 0, 2, 1] {
            crossover.set(to);
            assert!(run(&mut crossover, &mut last, 25) <= step, "to {to}");
        }
        assert!(run(&mut crossover, &mut last, 12_000) <= step);
        assert_eq!(last, [0.0, 1.0, 0.0]);
        assert!(crossover.is_settled());
    }

    #[test]
    fn a_crossover_settled_or_left_in_silence_comes_to_what_was_last_asked_for() {
        let mut crossover = Crossover::new(0_usize, 3.0, 48_000.0);
        crossover.set(1);
        crossover.step();
        crossover.set(2);
        crossover.settle();
        assert!(crossover.is_settled());
        assert_eq!(crossover.step(), Crossing::One(2));

        crossover.set(0);
        crossover.step();
        crossover.set(1);
        crossover.advance_silent(48_000);
        crossover.advance_silent(48_000);
        assert_eq!((crossover.is_settled(), crossover.target()), (true, 1));
        assert_eq!(crossover.step(), Crossing::One(1));
    }

    #[test]
    fn hann_fade_in_and_out_endpoints_symmetry_and_clamping() {
        assert_eq!(hann_fade_in(0.0), 0.0);
        assert!((hann_fade_in(0.5) - 0.5).abs() < 1e-6);
        assert!((hann_fade_in(1.0) - 1.0).abs() < 1e-7);
        assert_eq!(hann_fade_in(-0.5), 0.0);
        assert!((hann_fade_in(1.5) - 1.0).abs() < 1e-7);
        assert_eq!(hann_fade_in(f32::NAN), 0.0);

        assert!((hann_fade_out(0.0) - 1.0).abs() < 1e-7);
        assert!((hann_fade_out(0.5) - 0.5).abs() < 1e-6);
        assert_eq!(hann_fade_out(1.0), 0.0);
        // Clamps out-of-range inputs and sanitizes NaN.
        assert!((hann_fade_out(-0.5) - 1.0).abs() < 1e-7);
        assert_eq!(hann_fade_out(1.5), 0.0);
        assert_eq!(hann_fade_out(f32::NAN), 0.0);
        // Symmetric around 0.5 and complementary: hann_fade_in(t) + hann_fade_out(t) == 1.0.
        for t in [0.0_f32, 0.1, 0.25, 0.37, 0.5, 0.75, 1.0] {
            assert!((hann_fade_out(t) + hann_fade_out(1.0 - t) - 1.0).abs() < 1e-6);
            assert!((hann_fade_in(t) + hann_fade_out(t) - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn a_bypass_starts_idle_fades_out_after_use_and_settles_at_any_rate() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut bf = BypassFader::new(sr);
            assert!(bf.is_idle());
            assert_eq!(bf.step(true), BypassStep::Idle);
            assert!(matches!(bf.step(false), BypassStep::Active(w) if w > 0.0));
            assert!(!bf.is_idle());

            let mut settled = false;
            for _ in 0..((sr * 0.03) as usize) {
                if bf.step(true) == BypassStep::SettledBypass {
                    settled = true;
                    bf.mark_idle();
                    break;
                }
            }
            assert!(settled, "sr={sr}: the bypass did not settle");
            assert!(bf.is_idle());
            assert_eq!(bf.step(true), BypassStep::Idle);
        }
    }
}
