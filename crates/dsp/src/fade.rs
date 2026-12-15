//! Fades, the bypass every insert effect shares, and when a tail has gone quiet.

use crate::finite::sanitize_unit;
use crate::float::Float;
use crate::level::LIN_FLOOR;
use crate::rate::sanitize_sample_rate;
use crate::smooth::{Smoother, BYPASS_FADE_MS, CROSS_MS};

/// Drum-kit choke exponential fade-out duration (`3.5 ms` to `-60 dB`).
pub const CHOKE_MS: f64 = 3.5;
/// Fast forced-release duration (`10.0 ms` to `-60 dB`) used for voice stop/steal cleanup.
pub const FAST_RELEASE_MS: f64 = 10.0;

/// The level below which what is left of a tail is silence (`1e-7`, `-140 dB`): a
/// time-based effect, a filter, an envelope or a voice holding less than this has
/// stopped sounding, and one holding this much or more is still heard. It is read at
/// either width with [`Float::of`]. Below it a delay or a reverb whose input is silent
/// too may clear its lines, and a kernel may sleep through what follows, as hearing it
/// would leave it.
pub const TAIL_SILENCE_FLOOR: f64 = 1e-7;

/// How many frames past the longest a line is read back a delay, a reverb or a chorus
/// waits, its input and what it reads both below [`TAIL_SILENCE_FLOOR`], before what the
/// line holds is taken to have left it: the four frames a cubic reading between two
/// frames spans.
pub(crate) const DRAIN_MARGIN_FRAMES: u32 = 4;

/// A share of something, from `0.0` to `1.0`, that glides to where it is set and is
/// there once what is left of the way is silence.
#[derive(Clone, Copy, Debug)]
pub struct Weight(Smoother);

impl Weight {
    /// Resting at `at`, and gliding with a time constant of `time_ms`.
    pub fn new(at: f64, time_ms: f32, sample_rate: f64) -> Self {
        Self(Smoother::new(Self::share(at), time_ms, sample_rate))
    }

    /// A share is from none to all, and what is not a number is none.
    #[inline]
    fn share(of: f64) -> f64 {
        sanitize_unit(of)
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
        self.0.set_target(Self::share(to));
    }

    /// Is at once at `at`, and going nowhere.
    #[inline]
    pub fn snap(&mut self, at: f64) {
        self.0.snap(Self::share(at));
    }

    /// Is at once where it was going.
    #[inline]
    pub fn settle(&mut self) {
        self.0.snap(self.0.target());
    }

    /// Where it is for the next frame.
    #[inline]
    pub fn step(&mut self) -> f64 {
        if self.is_settled() {
            return self.0.current();
        }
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
/// click: for [`CROSS_MS`] both are heard, the one arrived at rising along
/// a raised cosine as the one left falls, gently at both ends.
///
/// A change asked for while one is under way turns back from where it has got to when
/// it is to the thing being left, and otherwise waits for the one under way to end, so
/// what is heard never jumps.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Crossover<M> {
    left: M,
    reached: M,
    /// What was asked for while a change was under way. Nothing waits at rest.
    waiting: Option<M>,
    /// How many frames a change takes.
    frames: u32,
    /// How many of them the change under way has come: all of them at rest.
    come: u32,
}

/// What is in the path for one frame of a [`Crossover`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Crossing<M> {
    /// One thing alone.
    One(M),
    /// Two together: `share` of `to`, from `0.0` to `1.0`, and the rest of `from`.
    Two { from: M, to: M, share: f64 },
}

/// What is heard of two readings while a [`Crossover`] crosses: `share` of what is
/// read at where it goes, and the rest of what is read at where it leaves.
#[inline]
pub(crate) fn crossed<F: Float>(from: F, to: F, share: F) -> F {
    from * (F::ONE - share) + to * share
}

impl<M: Copy + PartialEq> Crossover<M> {
    /// Resting at `at`, at `sample_rate`.
    pub fn new(at: M, sample_rate: f64) -> Self {
        let frames = (CROSS_MS * 0.001 * sanitize_sample_rate(sample_rate)).round() as u32;
        Self {
            left: at,
            reached: at,
            waiting: None,
            frames,
            come: frames,
        }
    }

    /// What it rests at or is on its way to: the last thing asked for.
    #[inline]
    pub fn target(&self) -> M {
        self.waiting.unwrap_or(self.reached)
    }

    /// Whether one thing alone is in the path and nothing waits.
    #[inline]
    pub(crate) fn is_settled(&self) -> bool {
        self.come >= self.frames
    }

    /// Asks for `to`.
    #[inline]
    pub fn set(&mut self, to: M) {
        if to == self.reached {
            self.waiting = None;
        } else if self.is_settled() {
            self.begin(to);
        } else if to == self.left {
            // Back the way it came, from as far as it has got: the curve is the same
            // either way.
            self.left = self.reached;
            self.reached = to;
            self.come = self.frames - self.come;
            self.waiting = None;
        } else {
            self.waiting = Some(to);
        }
    }

    /// Starts from rest, where nothing waits, towards `to`, which is not where it rests.
    #[inline]
    fn begin(&mut self, to: M) {
        self.left = self.reached;
        self.reached = to;
        self.come = 0;
    }

    /// Ends the change under way, and begins the one that waited for it.
    #[inline]
    fn arrive(&mut self) {
        self.come = self.frames;
        if let Some(next) = self.waiting.take() {
            self.begin(next);
        }
    }

    /// What is in the path for the next frame.
    #[inline]
    pub fn step(&mut self) -> Crossing<M> {
        if self.is_settled() {
            return Crossing::One(self.reached);
        }
        let (from, to) = (self.left, self.reached);
        if self.come + 1 < self.frames {
            self.come += 1;
            let share = raised_cosine(f64::from(self.come) / f64::from(self.frames));
            return Crossing::Two { from, to, share };
        }
        // The change ends with this frame, and one that waited begins with the next.
        self.arrive();
        Crossing::One(to)
    }

    /// Is at once at the last thing asked for.
    #[inline]
    pub fn settle(&mut self) {
        self.reached = self.target();
        self.left = self.reached;
        self.waiting = None;
        self.come = self.frames;
    }

    /// Moves on by `frames` in which nothing is heard, as that many calls to
    /// [`Self::step`] would.
    #[inline]
    pub fn advance_silent(&mut self, frames: usize) {
        let mut frames = u32::try_from(frames).unwrap_or(u32::MAX);
        // The change under way, and then the one that waits for it.
        while frames > 0 && !self.is_settled() {
            let rest = self.frames - self.come;
            if frames < rest {
                self.come += frames;
                return;
            }
            frames -= rest;
            self.arrive();
        }
    }
}

/// A raised cosine: from `0.0` at `0.0` to `1.0` at `1.0`, level at both ends, and as
/// far above a half past the middle as it is below it before.
#[inline]
fn raised_cosine<F: Float>(progress: F) -> F {
    let half = F::of(0.5);
    half - half * (F::of(std::f64::consts::PI) * progress).cos()
}

/// Smooth half-cosine (Hann) fade-in gain for normalized `progress ∈ [0.0, 1.0]`.
///
/// Maps `0.0 -> 0.0`, `0.5 -> 0.5`, and `1.0 -> 1.0` with zero slope at both endpoints.
/// Non-finite inputs return `0.0`.
#[inline]
pub fn hann_fade_in<F: Float>(progress: F) -> F {
    if !progress.is_finite() {
        return F::ZERO;
    }
    raised_cosine(progress.clamp(F::ZERO, F::ONE))
}

/// Smooth half-cosine (Hann) fade-out gain for normalized `progress ∈ [0.0, 1.0]`.
///
/// Maps `0.0 -> 1.0`, `0.5 -> 0.5`, and `1.0 -> 0.0` with zero slope at both endpoints.
/// Non-finite inputs return `0.0`.
#[inline]
pub fn hann_fade_out<F: Float>(progress: F) -> F {
    if !progress.is_finite() {
        return F::ZERO;
    }
    F::ONE - raised_cosine(progress.clamp(F::ZERO, F::ONE))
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

/// Shared click-free bypass crossfader, gliding in the bypass's fade time
/// (`smooth::BYPASS_FADE_MS`), and idle state machine composed by all 8 native
/// [`crate::effect::StereoEffect`] processors.
#[derive(Clone, Copy, Debug)]
pub struct BypassFader {
    wet: Weight,
    was_active: bool,
}

impl BypassFader {
    #[inline]
    pub fn new(sample_rate: f64) -> Self {
        Self {
            wet: Weight::new(1.0, BYPASS_FADE_MS, sample_rate),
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
            self.wet.is_settled() && self.wet.current() >= 1.0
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

    /// Moves on by `frames` in which nothing is heard, as that many calls to
    /// [`Self::step`] would: the fade goes on, and an effect that is not bypassed is in
    /// use.
    #[inline]
    pub fn advance_silent(&mut self, bypassed: bool, frames: usize) {
        if frames == 0 {
            return;
        }
        if bypassed && !self.was_active {
            self.wet.snap(0.0);
            return;
        }
        self.wet.set_target(if bypassed { 0.0 } else { 1.0 });
        self.wet.advance_silent(frames);
        self.was_active = true;
    }

    /// Advance bypass state by one audio sample.
    #[inline]
    pub fn step(&mut self, bypassed: bool) -> BypassStep {
        if bypassed && !self.was_active {
            self.wet.snap(0.0);
            return BypassStep::Idle;
        }
        self.wet.set_target(if bypassed { 0.0 } else { 1.0 });
        let w = self.wet.step();
        if bypassed && w <= 0.0 {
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
    fn a_crossing_hears_its_share_of_where_it_goes_and_the_rest_of_where_it_leaves() {
        assert_eq!(crossed(2.0_f64, 6.0, 0.25), 3.0);
        assert_eq!(crossed(2.0_f32, 6.0, 0.25), 3.0);
        assert_eq!(crossed(-1.0_f64, 1.0, 0.5), 0.0);
        assert_eq!(crossed(-1.0_f32, 1.0, 0.5), 0.0);
        // Where it has not begun, all of what it leaves; where it has ended, all of where
        // it goes, exactly.
        assert_eq!(crossed(0.3_f64, -0.7, 0.0), 0.3);
        assert_eq!(crossed(0.3_f64, -0.7, 1.0), -0.7);
        assert_eq!(crossed(0.3_f32, -0.7, 0.0), 0.3);
        assert_eq!(crossed(0.3_f32, -0.7, 1.0), -0.7);
    }

    #[test]
    fn a_tail_is_silent_below_minus_140_db_at_either_width() {
        use crate::float::Float;
        assert!((20.0 * TAIL_SILENCE_FLOOR.log10() + 140.0).abs() < 1e-9);
        assert!((20.0 * f32::of(TAIL_SILENCE_FLOOR).log10() + 140.0).abs() < 1e-4);
        // The narrow floor is the nearest narrow number to the wide one.
        let narrow = f64::from(f32::of(TAIL_SILENCE_FLOOR));
        assert!((narrow - TAIL_SILENCE_FLOOR).abs() <= narrow * f64::from(f32::EPSILON));
    }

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
        assert_eq!((weight.is_settled(), weight.current()), (true, 0.25));

        // It is a share: never less than none or more than all.
        weight.snap(2.0);
        assert_eq!(weight.current(), 1.0);
        weight.set_target(-0.5);
        weight.settle();
        assert_eq!(weight.current(), 0.0);
        weight.snap(0.5);
        weight.set_target(f64::NAN);
        weight.settle();
        assert_eq!(weight.current(), 0.0);
        assert_eq!(Weight::new(f64::NAN, 4.0, 48_000.0).current(), 0.0);
        assert_eq!(Weight::new(7.0, 4.0, 48_000.0).current(), 1.0);
    }

    /// How much of each of three things is heard in a frame.
    fn heard(crossing: Crossing<usize>) -> [f64; 3] {
        let mut heard = [0.0; 3];
        match crossing {
            Crossing::One(only) => heard[only] = 1.0,
            Crossing::Two { from, to, share } => {
                assert_ne!(from, to);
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
        let mut crossover = Crossover::new(0_usize, 48_000.0);
        assert!(crossover.is_settled());
        assert_eq!(crossover.step(), Crossing::One(0));

        crossover.set(1);
        assert_eq!(crossover.target(), 1);
        assert!(!crossover.is_settled());
        let mut last = [1.0, 0.0, 0.0];
        // It sets off gently, and no frame carries more than a two-hundredth of the way.
        let first = run(&mut crossover, &mut last, 1);
        let most = run(&mut crossover, &mut last, 4_000);
        assert!(first > 0.0 && first < most * 0.01, "{first} of {most}");
        assert!(most < 0.005, "{most}");
        assert!(crossover.is_settled());
        assert_eq!(crossover.step(), Crossing::One(1));
        // Asking for where it is changes nothing.
        crossover.set(1);
        assert_eq!(crossover.step(), Crossing::One(1));
    }

    #[test]
    fn a_crossover_takes_a_hundredth_of_a_second_at_any_rate() {
        for rate in [8_000.0, 22_050.0, 44_100.0, 48_000.0, 192_000.0] {
            let mut crossover = Crossover::new(0_usize, rate);
            crossover.set(1);
            let frames = (1_u32..)
                .find(|_| crossover.step() == Crossing::One(1))
                .unwrap();
            assert_eq!(f64::from(frames), (rate * 0.01_f64).round(), "at {rate}");
            // Halfway there, each is half of what is heard, to within a frame's worth.
            let mut crossover = Crossover::new(0_usize, rate);
            crossover.set(1);
            let mut halfway = Crossing::One(0);
            for _ in 0..frames / 2 {
                halfway = crossover.step();
            }
            let Crossing::Two { share, .. } = halfway else {
                panic!("{halfway:?}");
            };
            assert!(
                (share - 0.5).abs() < 2.0 / f64::from(frames),
                "at {rate}: {share}"
            );
        }
    }

    #[test]
    fn a_change_asked_for_during_another_never_makes_what_is_heard_jump() {
        let mut once = Crossover::new(0_usize, 48_000.0);
        once.set(1);
        let step = run(&mut once, &mut [1.0, 0.0, 0.0], 4_000);

        // Back to what was being left: it turns round from where it has got to.
        let mut crossover = Crossover::new(0_usize, 48_000.0);
        let mut last = [1.0, 0.0, 0.0];
        crossover.set(1);
        run(&mut crossover, &mut last, 200);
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
        run(&mut crossover, &mut last, 200);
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
    fn what_is_asked_for_as_a_change_ends_is_what_it_comes_to() {
        // On each frame around the one a change ends with, with another waiting, ask
        // for a fourth thing, or for the one that waits again.
        let ends = {
            let mut crossover = Crossover::new(0_usize, 48_000.0);
            crossover.set(1);
            (1..)
                .find(|_| matches!(crossover.step(), Crossing::One(1)))
                .unwrap()
        };
        // The most that what is heard moves in a frame of one change alone.
        let step = {
            let mut once = Crossover::new(0_usize, 48_000.0);
            once.set(1);
            run(&mut once, &mut [1.0, 0.0, 0.0], 4_000)
        };
        for asked in [2_usize, 0] {
            for at in ends - 2..=ends + 2 {
                let mut crossover = Crossover::new(0_usize, 48_000.0);
                let mut last = [1.0, 0.0, 0.0];
                crossover.set(1);
                run(&mut crossover, &mut last, 70);
                crossover.set(2);
                assert!(run(&mut crossover, &mut last, at - 70) <= step);
                crossover.set(asked);
                assert_eq!(crossover.target(), asked, "asked at {at}");
                assert!(
                    run(&mut crossover, &mut last, 12_000) <= step,
                    "asked at {at}"
                );
                assert!(crossover.is_settled());
                assert_eq!(crossover.step(), Crossing::One(asked), "asked at {at}");
            }
        }
    }

    #[test]
    fn a_crossover_left_in_silence_is_where_as_many_frames_heard_would_leave_it() {
        for frames in [0, 1, 409, 410, 411, 500, 889, 890, 891, 2_000, 48_000] {
            let mut heard = Crossover::new(0_usize, 48_000.0);
            heard.set(1);
            for _ in 0..70 {
                heard.step();
            }
            // A third thing waits for the change under way.
            heard.set(2);
            let mut silent = heard;
            for _ in 0..frames {
                heard.step();
            }
            silent.advance_silent(frames);
            assert_eq!(silent.is_settled(), heard.is_settled(), "{frames}");
            assert_eq!(silent.target(), heard.target(), "{frames}");
            for _ in 0..3 {
                assert_eq!(silent.step(), heard.step(), "{frames}");
            }
        }
        // However long the silence, it ends at rest at what was asked for last.
        let mut silent = Crossover::new(0_usize, 48_000.0);
        silent.set(1);
        silent.step();
        silent.set(2);
        // One more than the widest count a crossover keeps.
        silent.advance_silent(usize::try_from(u64::from(u32::MAX) + 1).unwrap_or(usize::MAX));
        assert!(silent.is_settled());
        assert_eq!(silent.step(), Crossing::One(2));
    }

    #[test]
    fn asking_again_for_what_is_being_reached_forgets_what_waited() {
        let mut crossover = Crossover::new(0_usize, 48_000.0);
        crossover.set(1);
        crossover.step();
        crossover.set(2);
        assert_eq!(crossover.target(), 2);
        crossover.set(1);
        assert_eq!(crossover.target(), 1);
        // It comes to rest there, and goes nowhere after.
        for _ in 0..2_000 {
            crossover.step();
        }
        assert_eq!(crossover.step(), Crossing::One(1));
    }

    #[test]
    fn a_settled_crossover_is_at_what_was_last_asked_for() {
        let mut crossover = Crossover::new(0_usize, 48_000.0);
        crossover.set(1);
        crossover.step();
        crossover.set(2);
        crossover.settle();
        assert!(crossover.is_settled());
        assert_eq!(crossover.step(), Crossing::One(2));
        // Nothing waits after it, so the next change is the only one made.
        crossover.set(0);
        for _ in 0..2_000 {
            crossover.step();
        }
        assert_eq!(crossover.step(), Crossing::One(0));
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
    fn a_fade_is_the_same_curve_at_either_width() {
        for i in -4..=36 {
            let t = f64::from(i) / 32.0;
            let (wide_in, narrow_in) = (hann_fade_in(t), hann_fade_in(t as f32));
            let (wide_out, narrow_out) = (hann_fade_out(t), hann_fade_out(t as f32));
            assert!((wide_in - f64::from(narrow_in)).abs() < 1e-7, "{t}");
            assert!((wide_out - f64::from(narrow_out)).abs() < 1e-7, "{t}");
        }
        for ends in [0.0_f32, 1.0] {
            assert_eq!(hann_fade_in(ends), ends);
            assert_eq!(hann_fade_out(ends), 1.0 - ends);
        }
        assert_eq!(hann_fade_in(f64::INFINITY), 0.0);
        assert_eq!(hann_fade_out(f64::NAN), 0.0);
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
            // Bypassed and idle, it is settled for a bypass and not for being heard.
            assert!(bf.is_settled_for(true));
            assert!(!bf.is_settled_for(false));
        }
    }

    #[test]
    fn a_bypass_fades_all_the_way_out_before_its_effect_leaves_the_path() {
        let mut bf = BypassFader::new(48_000.0);
        for _ in 0..4_800 {
            bf.step(false);
        }
        assert!(bf.is_settled_for(false));
        // Each frame less of the effect is heard, down to silence, and only then is it out.
        let mut last = 1.0;
        let mut out = false;
        for _ in 0..4_800 {
            match bf.step(true) {
                BypassStep::Active(share) => {
                    assert!(share < last, "{share} after {last}");
                    last = share;
                }
                BypassStep::SettledBypass => {
                    out = true;
                    break;
                }
                BypassStep::Idle => panic!("idle before it was marked so"),
            }
        }
        assert!(out);
        assert!(last < 1e-5, "it left the path from {last}");
    }

    #[test]
    fn an_effect_bypassed_before_it_is_heard_fades_in_when_it_is_first_wanted() {
        let mut bf = BypassFader::new(48_000.0);
        assert!(bf.check_idle_bypass(true));
        assert!(matches!(bf.step(false), BypassStep::Active(share) if share < 0.1));
        // One that is wanted from the start is there whole.
        let mut bf = BypassFader::new(48_000.0);
        assert!(!bf.check_idle_bypass(false));
        assert_eq!(bf.step(false), BypassStep::Active(1.0));
    }

    #[test]
    fn a_bypass_left_in_silence_is_where_as_many_frames_heard_would_leave_it() {
        // Whether it has been stepped before or is as it was made.
        let befores = [Some(true), Some(false), None];
        for frames in [0, 1, 10, 100, 2_000] {
            for (before, during) in befores.into_iter().flat_map(|b| [(b, true), (b, false)]) {
                let mut heard = BypassFader::new(48_000.0);
                for _ in 0..10 {
                    if let Some(before) = before {
                        heard.step(before);
                    }
                }
                let mut silent = heard;
                for _ in 0..frames {
                    heard.step(during);
                }
                silent.advance_silent(during, frames);
                let case = format!("{frames} frames, bypassed {before:?} then {during}");
                assert_eq!(silent.is_idle(), heard.is_idle(), "{case}");
                // Whichever way they go next, they go from the same place.
                for next in [during, !during] {
                    let (mut silent, mut heard) = (silent, heard);
                    for _ in 0..3 {
                        assert_eq!(silent.step(next), heard.step(next), "{case} then {next}");
                    }
                }
            }
        }
    }
}
