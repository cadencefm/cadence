//! Pure, zero-allocation sample playback DSP: 4-point Catmull-Rom cubic Hermite
//! stereo sample lookup and [`SamplerCursor`] supporting One-Shot (`Off`),
//! crossfaded `Forward` looping, and crossfaded `PingPong` looping.

use crate::finite::{sanitize_at_least, sanitize_clamp, sanitize_sample};
use crate::interp::hermite4;
use crate::rate::sanitize_sample_rate;

modes! {
    /// How a sample region repeats while a voice holds it.
    #[derive(Default)]
    pub enum SampleLoopMode {
        #[default]
        Off,
        Forward,
        PingPong,
    }
}

/// The fewest frames a loop holds: a stretch of one frame goes nowhere, and a region with
/// room for fewer plays through once.
///
/// A voice plays a forward loop of N frames with a crossfade of X frames through once,
/// then from X frames past its start, so it repeats every N - X frames, its last X frames
/// blended toward its first. The crossfade is never so long that fewer than this many
/// frames repeat. A ping-pong loop turns on its first frame and on its last, and blends
/// the frames nearest each turn with their mirror over no more than half the frames
/// between the turns, so a loop of this many frames alternates its two.
pub const MIN_LOOP_FRAMES: usize = 2;

/// Decoded audio as a sampler voice reads it: one or two channels of equal
/// length at one sample rate.
#[derive(Clone, Debug, PartialEq)]
pub struct SampleFrames {
    sample_rate: u32,
    left: Box<[f32]>,
    right: Option<Box<[f32]>>,
}

impl SampleFrames {
    /// `None` when a right channel is given whose length differs from the left's.
    pub fn new(sample_rate: u32, left: Box<[f32]>, right: Option<Box<[f32]>>) -> Option<Self> {
        if right.as_ref().is_some_and(|r| r.len() != left.len()) {
            return None;
        }
        Some(Self {
            sample_rate,
            left,
            right,
        })
    }

    #[inline]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    #[inline]
    pub fn frames(&self) -> usize {
        self.left.len()
    }

    #[inline]
    pub fn left(&self) -> &[f32] {
        &self.left
    }

    #[inline]
    pub fn right(&self) -> Option<&[f32]> {
        self.right.as_deref()
    }

    /// The frame at `index`, held at the last frame past the end; a mono
    /// sample answers with its one channel on both sides.
    #[inline]
    pub fn frame_stereo(&self, index: usize) -> [f32; 2] {
        let idx = index.min(self.frames().saturating_sub(1));
        let l = self.left.get(idx).copied().unwrap_or(0.0);
        let r = self
            .right
            .as_ref()
            .and_then(|ch| ch.get(idx).copied())
            .unwrap_or(l);
        [l, r]
    }

    pub fn duration_seconds(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frames() as f64 / f64::from(self.sample_rate)
        }
    }
}

/// Pure playback window and loop configuration for [`SamplerCursor`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SamplerRegion {
    pub sample_start: usize,
    pub sample_end: usize,
    pub loop_mode: SampleLoopMode,
    pub loop_start: usize,
    pub loop_end: usize,
    pub loop_xfade_ms: f32,
}

impl Default for SamplerRegion {
    fn default() -> Self {
        Self {
            sample_start: 0,
            sample_end: 0,
            loop_mode: SampleLoopMode::Off,
            loop_start: 0,
            loop_end: 0,
            loop_xfade_ms: 0.0,
        }
    }
}

/// 4-point Catmull-Rom cubic Hermite stereo lookup into `sample` at fractional
/// frame `pos`, clamped strictly inside `[min_idx, max_excl)`.
#[inline]
pub fn sample_hermite_stereo_f64(
    sample: &SampleFrames,
    pos: f64,
    min_idx: usize,
    max_excl: usize,
) -> [f64; 2] {
    let bound_end = max_excl.min(sample.frames());
    if !pos.is_finite() || bound_end == 0 || min_idx >= bound_end {
        return [0.0, 0.0];
    }
    let last = bound_end - 1;
    let base = (pos.floor() as isize).clamp(min_idx as isize, last as isize) as usize;
    let frac = (pos - base as f64).clamp(0.0, 1.0);
    let i_m1 = base.saturating_sub(1).max(min_idx);
    let i_0 = base;
    let i_1 = (base + 1).min(last);
    let i_2 = (base + 2).min(last);
    let fm1 = sample.frame_stereo(i_m1);
    let f0 = sample.frame_stereo(i_0);
    let f1 = sample.frame_stereo(i_1);
    let f2 = sample.frame_stereo(i_2);
    [
        sanitize_sample(hermite4(
            f64::from(fm1[0]),
            f64::from(f0[0]),
            f64::from(f1[0]),
            f64::from(f2[0]),
            frac,
        )),
        sanitize_sample(hermite4(
            f64::from(fm1[1]),
            f64::from(f0[1]),
            f64::from(f1[1]),
            f64::from(f2[1]),
            frac,
        )),
    ]
}

/// The region a voice plays of a sample of `frames` frames cropped from `start` to
/// `end`: its first frame and the frame after its last. It holds at least one frame and
/// lies inside the sample. Its end gives way to its start, and its start moves back only
/// as far as the sample needs to hold it, as a loop's do in [`played_loop`]. An end at
/// `0` is the sample's end. None when the sample has no frames.
#[inline]
pub fn played_region(start: usize, end: usize, frames: usize) -> Option<(usize, usize)> {
    let last = frames.checked_sub(1)?;
    let start = start.min(last);
    let end = if end == 0 {
        frames
    } else {
        end.max(start + 1).min(frames)
    };
    Some((start, end))
}

/// The loop a voice plays in a region from `start` to `end`: the one from `loop_start`
/// to `loop_end`, kept inside the region and at least [`MIN_LOOP_FRAMES`] long. Its end
/// gives way to its start, and its start moves back only as far as the region needs to
/// hold it. A loop that ends at `0` runs to the end of the region. None when the region
/// has no room for a loop.
#[inline]
pub fn played_loop(
    start: usize,
    end: usize,
    loop_start: usize,
    loop_end: usize,
) -> Option<(usize, usize)> {
    let latest = end
        .checked_sub(MIN_LOOP_FRAMES)
        .filter(|latest| *latest >= start)?;
    let l_start = loop_start.max(start).min(latest);
    let l_end = if loop_end == 0 {
        end
    } else {
        loop_end.max(l_start + MIN_LOOP_FRAMES).min(end)
    };
    Some((l_start, l_end))
}

/// Zero-allocation sample playback cursor supporting One-Shot (`Off`) with
/// click-free 1.5 ms end-of-region tail fade, crossfaded `Forward` looping, and
/// crossfaded `PingPong` looping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SamplerCursor {
    pos: f64,
    pingpong_dir: f64,
    pingpong_entered: bool,
    playing: bool,
}

impl Default for SamplerCursor {
    fn default() -> Self {
        Self::new(0, false)
    }
}

impl SamplerCursor {
    #[inline]
    pub const fn new(sample_start: usize, playing: bool) -> Self {
        Self {
            pos: sample_start as f64,
            pingpong_dir: 1.0,
            pingpong_entered: false,
            playing,
        }
    }

    #[inline]
    pub fn retrigger(&mut self, sample_start: usize) {
        self.pos = sample_start as f64;
        self.pingpong_dir = 1.0;
        self.pingpong_entered = false;
        self.playing = true;
    }

    #[inline]
    pub const fn is_playing(self) -> bool {
        self.playing
    }

    /// Current source-frame position of the playback head.
    #[inline]
    pub const fn position(self) -> f64 {
        self.pos
    }

    #[inline]
    pub fn stop(&mut self) {
        self.playing = false;
    }

    /// Advance the playback head by one output frame at `step_ratio` source frames
    /// per output frame and return the interpolated stereo `[f64; 2]` sample.
    ///
    /// A step ratio past either end of `0.0..=f64::MAX` is that end, so one with no end
    /// steps as the largest there is, and one that is not a number ends the voice, as a
    /// head that is not at a number does.
    #[inline]
    pub fn step(
        &mut self,
        sample: &SampleFrames,
        region: SamplerRegion,
        step_ratio: f64,
        sample_rate: f64,
    ) -> [f64; 2] {
        if !self.playing || !self.pos.is_finite() || step_ratio.is_nan() {
            self.playing = false;
            return [0.0, 0.0];
        }
        let step_ratio = sanitize_clamp(step_ratio, 0.0, f64::MAX, 0.0);
        let sr = sanitize_sample_rate(sample_rate);
        let Some((start, end)) =
            played_region(region.sample_start, region.sample_end, sample.frames())
        else {
            self.playing = false;
            return [0.0, 0.0];
        };

        let looped = played_loop(start, end, region.loop_start, region.loop_end);
        match (region.loop_mode, looped) {
            (SampleLoopMode::Forward, Some((l_start, l_end))) => {
                let xfade_ms = f64::from(sanitize_at_least(region.loop_xfade_ms, 0.0));
                let xfade_frames = ((xfade_ms * 0.001) * f64::from(sample.sample_rate())) as usize;
                let frames = l_end - l_start;
                let xf = xfade_frames.min(frames / 2).min(frames - MIN_LOOP_FRAMES);
                let loop_period = (frames - xf) as f64;
                if self.pos >= l_end as f64 {
                    self.pos = (l_start + xf) as f64 + (self.pos - l_end as f64) % loop_period;
                }
                let mut out = sample_hermite_stereo_f64(sample, self.pos, start, l_end);
                if xf > 0 && self.pos >= (l_end - xf) as f64 {
                    let alpha = ((self.pos - (l_end - xf) as f64) / xf as f64).clamp(0.0, 1.0);
                    let mirror_pos = l_start as f64 + (self.pos - (l_end - xf) as f64);
                    let head = sample_hermite_stereo_f64(sample, mirror_pos, l_start, l_end);
                    out[0] = out[0] * (1.0 - alpha) + head[0] * alpha;
                    out[1] = out[1] * (1.0 - alpha) + head[1] * alpha;
                }
                self.pos += step_ratio;
                out
            }
            (SampleLoopMode::PingPong, Some((l_start, l_end))) => {
                let lo = l_start as f64;
                let hi = (l_end - 1) as f64;
                let mut out = sample_hermite_stereo_f64(sample, self.pos, start, l_end);
                let xfade_ms = f64::from(sanitize_at_least(region.loop_xfade_ms, 0.0));
                let xfade_frames = ((xfade_ms * 0.001) * f64::from(sample.sample_rate())) as usize;
                let xf = xfade_frames.min((l_end - l_start - 1) / 2);
                if xf > 0 {
                    let xf_f = xf as f64;
                    let d_hi = (hi - self.pos).max(0.0);
                    if d_hi < xf_f {
                        let w = 0.5 * (1.0 - d_hi / xf_f);
                        let mirror_pos = (hi - xf_f + d_hi).clamp(lo, hi);
                        let mirror = sample_hermite_stereo_f64(sample, mirror_pos, l_start, l_end);
                        out[0] = out[0] * (1.0 - w) + mirror[0] * w;
                        out[1] = out[1] * (1.0 - w) + mirror[1] * w;
                    } else if self.pingpong_entered {
                        let d_lo = (self.pos - lo).max(0.0);
                        if d_lo < xf_f {
                            let w = 0.5 * (1.0 - d_lo / xf_f);
                            let mirror_pos = (lo + xf_f - d_lo).clamp(lo, hi);
                            let mirror =
                                sample_hermite_stereo_f64(sample, mirror_pos, l_start, l_end);
                            out[0] = out[0] * (1.0 - w) + mirror[0] * w;
                            out[1] = out[1] * (1.0 - w) + mirror[1] * w;
                        }
                    }
                }
                self.pos += step_ratio * self.pingpong_dir;
                if self.pos > hi || (self.pos < lo && self.pingpong_dir < 0.0) {
                    let span = hi - lo;
                    let two_span = 2.0 * span;
                    let offset = if self.pingpong_dir > 0.0 {
                        self.pos - lo
                    } else {
                        two_span - (self.pos - lo)
                    };
                    let cyc = offset.rem_euclid(two_span);
                    if cyc <= span {
                        self.pos = lo + cyc;
                        self.pingpong_dir = 1.0;
                    } else {
                        self.pos = lo + (two_span - cyc);
                        self.pingpong_dir = -1.0;
                    }
                    self.pingpong_entered = true;
                }
                out
            }
            // Not looping, or no room for a loop.
            _ => {
                if self.pos >= end as f64 {
                    self.playing = false;
                    return [0.0, 0.0];
                }
                let raw = sample_hermite_stereo_f64(sample, self.pos, start, end);
                let remain_out = (end as f64 - self.pos).max(0.0) / step_ratio.max(1e-6);
                let fade_out = (0.0015 * sr).max(8.0);
                let tail = (remain_out / fade_out).clamp(0.0, 1.0);
                self.pos += step_ratio;
                [raw[0] * tail, raw[1] * tail]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_sample(left: Vec<f32>, right: Option<Vec<f32>>, sample_rate: u32) -> SampleFrames {
        SampleFrames::new(
            sample_rate,
            left.into_boxed_slice(),
            right.map(Vec::into_boxed_slice),
        )
        .expect("channels of equal length")
    }

    /// What a voice plays at a step ratio, frame by frame, and whether it still plays.
    fn stepped(mode: SampleLoopMode, step_ratio: f64) -> (Vec<u64>, bool) {
        let left: Vec<f32> = (0..256).map(|i| (i as f32 * 0.37).sin()).collect();
        let sample = make_sample(left, None, 48_000);
        let region = SamplerRegion {
            loop_mode: mode,
            ..SamplerRegion::default()
        };
        let mut cursor = SamplerCursor::new(3, true);
        let heard = (0..64)
            .map(|_| cursor.step(&sample, region, step_ratio, 48_000.0)[0].to_bits())
            .collect();
        (heard, cursor.is_playing())
    }

    #[test]
    fn an_endless_step_ratio_plays_as_the_largest_there_is() {
        for mode in [
            SampleLoopMode::Off,
            SampleLoopMode::Forward,
            SampleLoopMode::PingPong,
        ] {
            assert_eq!(
                stepped(mode, f64::INFINITY),
                stepped(mode, f64::MAX),
                "{mode:?}"
            );
            // Under the bottom is the bottom.
            assert_eq!(
                stepped(mode, f64::NEG_INFINITY),
                stepped(mode, 0.0),
                "{mode:?}"
            );
            assert_eq!(stepped(mode, -3.0), stepped(mode, 0.0), "{mode:?}");
        }
        // A one-shot stepping past all of what it plays in one frame has ended, and what
        // it gave in that frame is silence.
        for ratio in [f64::INFINITY, f64::MAX] {
            let (heard, playing) = stepped(SampleLoopMode::Off, ratio);
            assert!(!playing, "{ratio}");
            assert!(f64::from_bits(heard[0]).abs() < 1e-7, "{ratio}");
            assert!(
                heard[1..].iter().all(|&bits| f64::from_bits(bits) == 0.0),
                "{ratio}"
            );
        }
    }

    #[test]
    fn a_step_ratio_that_is_not_a_number_ends_the_voice() {
        for mode in [
            SampleLoopMode::Off,
            SampleLoopMode::Forward,
            SampleLoopMode::PingPong,
        ] {
            let (heard, playing) = stepped(mode, f64::NAN);
            assert!(!playing, "{mode:?}");
            assert!(
                heard.iter().all(|&bits| f64::from_bits(bits) == 0.0),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn a_loop_crossfade_under_nothing_with_no_end_or_no_number_is_none() {
        let left: Vec<f32> = (0..256).map(|i| (i as f32 * 0.37).sin()).collect();
        let sample = make_sample(left, None, 48_000);
        let played = |mode, xfade_ms: f32| {
            let region = SamplerRegion {
                loop_mode: mode,
                loop_xfade_ms: xfade_ms,
                ..SamplerRegion::default()
            };
            let mut cursor = SamplerCursor::new(0, true);
            (0..1_024)
                .map(|_| cursor.step(&sample, region, 0.75, 48_000.0)[0].to_bits())
                .collect::<Vec<_>>()
        };
        for mode in [SampleLoopMode::Forward, SampleLoopMode::PingPong] {
            let none = played(mode, 0.0);
            for given in [-2.0, f32::NEG_INFINITY, f32::INFINITY, f32::NAN] {
                assert_eq!(played(mode, given), none, "{mode:?} {given}");
            }
            // The longest a loop takes is half of it, however long one is asked for.
            let half = played(mode, 128.0 / 48.0);
            assert_ne!(half, none, "{mode:?}");
            assert_eq!(played(mode, f32::MAX), half, "{mode:?}");
        }
    }

    #[test]
    fn sample_hermite_interpolates_linear_ramp_exactly_and_guards_edges() {
        let left: Vec<f32> = (0..16).map(|i| i as f32 * 0.05).collect();
        let right: Vec<f32> = (0..16).map(|i| -(i as f32) * 0.05).collect();
        let sample = make_sample(left, Some(right), 48_000);

        let mid = sample_hermite_stereo_f64(&sample, 5.25, 0, 16);
        assert!((mid[0] - 5.25 * 0.05).abs() < 1e-6, "got {mid:?}");
        assert!((mid[1] + 5.25 * 0.05).abs() < 1e-6, "got {mid:?}");

        // Non-finite pos and empty bounds return silence cleanly.
        assert_eq!(
            sample_hermite_stereo_f64(&sample, f64::NAN, 0, 16),
            [0.0, 0.0]
        );
        assert_eq!(sample_hermite_stereo_f64(&sample, 2.0, 5, 5), [0.0, 0.0]);
        let empty = make_sample(vec![], None, 48_000);
        assert_eq!(sample_hermite_stereo_f64(&empty, 0.0, 0, 1), [0.0, 0.0]);
    }

    #[test]
    fn oneshot_fades_tail_cleanly_and_stops_at_region_end() {
        let sr = 48_000.0;
        let sample = make_sample(vec![0.8; 256], None, 48_000);
        let region = SamplerRegion {
            sample_start: 16,
            sample_end: 200,
            loop_mode: SampleLoopMode::Off,
            ..SamplerRegion::default()
        };
        let mut cursor = SamplerCursor::new(region.sample_start, true);
        let mut frames = Vec::new();
        while cursor.is_playing() {
            let y = cursor.step(&sample, region, 1.0, sr);
            if cursor.is_playing() {
                frames.push(y[0]);
            }
        }
        assert_eq!(frames.len(), 200 - 16);
        assert!((frames[0] - 0.8).abs() < 1e-6);
        // Final active frame should be faded down close to zero by the 1.5 ms tail fade.
        let last = *frames.last().unwrap();
        assert!(
            (0.0..0.05).contains(&last),
            "expected faded tail, got {last}"
        );
        assert_eq!(cursor.step(&sample, region, 1.0, sr), [0.0, 0.0]);
    }

    #[test]
    fn a_voice_on_a_sample_with_no_frames_stops_at_once() {
        let empty = make_sample(Vec::new(), None, 48_000);
        for loop_mode in [SampleLoopMode::Off, SampleLoopMode::Forward] {
            let region = SamplerRegion {
                loop_mode,
                ..SamplerRegion::default()
            };
            let mut cursor = SamplerCursor::new(0, true);
            assert_eq!(cursor.step(&empty, region, 1.0, 48_000.0), [0.0, 0.0]);
            assert!(!cursor.is_playing(), "{loop_mode:?}");
        }
    }

    #[test]
    fn a_region_played_lies_inside_its_sample_and_holds_a_frame() {
        assert_eq!(played_region(100, 900, 1_000), Some((100, 900)));
        // An end at 0, or past the sample's end, is the sample's end.
        assert_eq!(played_region(100, 0, 1_000), Some((100, 1_000)));
        assert_eq!(played_region(100, 5_000, 1_000), Some((100, 1_000)));
        // An end at or before the start gives way to it.
        assert_eq!(played_region(600, 300, 1_000), Some((600, 601)));
        assert_eq!(played_region(600, 600, 1_000), Some((600, 601)));
        // A start at or past the sample's end moves back to its last frame.
        assert_eq!(played_region(1_000, 0, 1_000), Some((999, 1_000)));
        assert_eq!(played_region(5_000, 6_000, 1_000), Some((999, 1_000)));
        assert_eq!(played_region(usize::MAX, usize::MAX, 1), Some((0, 1)));
        assert_eq!(played_region(0, 0, 0), None);

        // A voice plays the region and stops at its end.
        let sample = make_sample((0..64).map(|i| i as f32 / 64.0).collect(), None, 48_000);
        let region = SamplerRegion {
            sample_start: 40,
            sample_end: 20,
            ..SamplerRegion::default()
        };
        let mut cursor = SamplerCursor::new(region.sample_start, true);
        let played = (0..64)
            .take_while(|_| {
                cursor.step(&sample, region, 1.0, 48_000.0);
                cursor.is_playing()
            })
            .count();
        assert_eq!(played, 1);
    }

    #[test]
    fn a_loop_with_no_end_written_runs_to_the_end_of_what_is_played() {
        assert_eq!(played_loop(0, 2400, 0, 0), Some((0, 2400)));
        assert_eq!(played_loop(100, 2400, 0, 0), Some((100, 2400)));
        // An end that is written stays inside what is played and after the loop's start.
        assert_eq!(played_loop(0, 2400, 600, 1200), Some((600, 1200)));
        assert_eq!(played_loop(0, 2400, 600, 5000), Some((600, 2400)));
    }

    #[test]
    fn a_loop_played_holds_the_fewest_frames_a_loop_holds_or_is_not_played() {
        let gap = MIN_LOOP_FRAMES;
        assert_eq!(played_loop(0, 2400, 600, 300), Some((600, 600 + gap)));
        assert_eq!(played_loop(0, 2400, 600, 601), Some((600, 600 + gap)));
        assert_eq!(played_loop(0, 2400, 2399, 0), Some((2400 - gap, 2400)));
        assert_eq!(played_loop(10, 10 + gap, 50, 0), Some((10, 10 + gap)));
        assert_eq!(played_loop(10, 10 + gap - 1, 10, 0), None);
        for (start, end) in [(0, 0), (0, 1), (5, 5), (7, 3), (usize::MAX - 1, usize::MAX)] {
            for (loop_start, loop_end) in [(0, 0), (0, 1), (start, end), (usize::MAX, 0)] {
                let looped = played_loop(start, end, loop_start, loop_end);
                assert!(
                    looped.is_none_or(|(l_start, l_end)| {
                        start <= l_start && l_start + gap <= l_end && l_end <= end
                    }),
                    "{start}..{end} {loop_start}..{loop_end}: {looped:?}"
                );
            }
        }

        // A voice asked to loop a region with no room for a loop plays it through once.
        let sample = make_sample(vec![0.5; 64], None, 48_000);
        let region = SamplerRegion {
            sample_start: 10,
            sample_end: 10 + gap - 1,
            loop_mode: SampleLoopMode::Forward,
            ..SamplerRegion::default()
        };
        for mode in [SampleLoopMode::Forward, SampleLoopMode::PingPong] {
            let region = SamplerRegion {
                loop_mode: mode,
                ..region
            };
            let mut cursor = SamplerCursor::new(region.sample_start, true);
            let played = (0..64)
                .take_while(|_| {
                    cursor.step(&sample, region, 1.0, 48_000.0);
                    cursor.is_playing()
                })
                .count();
            assert!(played < 8, "{mode:?} played {played} steps");
        }
    }

    /// What a voice plays of `sample`, one frame a step, at the sample's own rate.
    fn played(sample: &SampleFrames, region: SamplerRegion, steps: usize) -> Vec<f64> {
        let rate = f64::from(sample.sample_rate());
        let mut cursor = SamplerCursor::new(region.sample_start, true);
        (0..steps)
            .map(|_| cursor.step(sample, region, 1.0, rate)[0])
            .collect()
    }

    /// One frame of a sample heard, or two blended, so much of the second as the weight.
    #[derive(Clone, Copy, Debug)]
    enum Heard {
        At(usize),
        Blend(usize, usize, f64),
    }

    /// The values of `heard` in `sample`.
    fn heard(sample: &SampleFrames, heard: &[Heard]) -> Vec<f64> {
        let at = |frame: usize| f64::from(sample.left()[frame]);
        let value = |heard: &Heard| match *heard {
            Heard::At(frame) => at(frame),
            Heard::Blend(frame, other, weight) => at(frame) * (1.0 - weight) + at(other) * weight,
        };
        heard.iter().map(value).collect()
    }

    /// `frames` frames at `rate`, each a different multiple of a 16th, so a blend of two is
    /// exact.
    fn sixteenths(rate: u32, frames: usize) -> SampleFrames {
        make_sample((1..=frames).map(|n| n as f32 / 16.0).collect(), None, rate)
    }

    #[test]
    fn a_loop_of_two_to_four_frames_plays_its_frames_in_turn_through_every_pass() {
        use Heard::{At, Blend};
        let sample = sixteenths(48_000, 10);
        // Four milliseconds is 192 frames at 48 kHz: more than any of these loops holds.
        let region = |loop_mode, frames, loop_xfade_ms| SamplerRegion {
            loop_mode,
            loop_start: 3,
            loop_end: 3 + frames,
            loop_xfade_ms,
            ..SamplerRegion::default()
        };
        let half = 0.5;
        let (forward, pingpong) = (SampleLoopMode::Forward, SampleLoopMode::PingPong);
        let cases: [(SampleLoopMode, usize, f32, &[Heard]); 12] = [
            (forward, 2, 0.0, &[At(3), At(4), At(3), At(4), At(3), At(4)]),
            (forward, 2, 4.0, &[At(3), At(4), At(3), At(4), At(3), At(4)]),
            (
                forward,
                3,
                0.0,
                &[
                    At(3),
                    At(4),
                    At(5),
                    At(3),
                    At(4),
                    At(5),
                    At(3),
                    At(4),
                    At(5),
                ],
            ),
            // A crossfade of one frame: each pass after the first starts a frame on.
            (
                forward,
                3,
                4.0,
                &[At(3), At(4), At(5), At(4), At(5), At(4), At(5)],
            ),
            (
                forward,
                4,
                0.0,
                &[At(3), At(4), At(5), At(6), At(3), At(4), At(5), At(6)],
            ),
            // A crossfade of two frames: the last is blended halfway toward the second.
            (
                forward,
                4,
                4.0,
                &[
                    At(3),
                    At(4),
                    At(5),
                    Blend(6, 4, half),
                    At(5),
                    Blend(6, 4, half),
                    At(5),
                    Blend(6, 4, half),
                ],
            ),
            // Each turn is on the loop's first frame or its last.
            (
                pingpong,
                2,
                0.0,
                &[At(3), At(4), At(3), At(4), At(3), At(4)],
            ),
            (
                pingpong,
                2,
                4.0,
                &[At(3), At(4), At(3), At(4), At(3), At(4)],
            ),
            (
                pingpong,
                3,
                0.0,
                &[
                    At(3),
                    At(4),
                    At(5),
                    At(4),
                    At(3),
                    At(4),
                    At(5),
                    At(4),
                    At(3),
                ],
            ),
            // A blend of one frame at each turn, with the frame inside it; none on the
            // first frame of the first pass, which is no turn.
            (
                pingpong,
                3,
                4.0,
                &[
                    At(3),
                    At(4),
                    Blend(5, 4, half),
                    At(4),
                    Blend(3, 4, half),
                    At(4),
                    Blend(5, 4, half),
                    At(4),
                    Blend(3, 4, half),
                ],
            ),
            (
                pingpong,
                4,
                0.0,
                &[
                    At(3),
                    At(4),
                    At(5),
                    At(6),
                    At(5),
                    At(4),
                    At(3),
                    At(4),
                    At(5),
                    At(6),
                    At(5),
                    At(4),
                    At(3),
                ],
            ),
            (
                pingpong,
                4,
                4.0,
                &[
                    At(3),
                    At(4),
                    At(5),
                    Blend(6, 5, half),
                    At(5),
                    At(4),
                    Blend(3, 4, half),
                    At(4),
                    At(5),
                    Blend(6, 5, half),
                    At(5),
                    At(4),
                    Blend(3, 4, half),
                ],
            ),
        ];
        for (mode, frames, xfade_ms, looped) in cases {
            // Frames 0 to 2 lead into the loop.
            let expected: Vec<Heard> = [At(0), At(1), At(2)]
                .iter()
                .chain(looped)
                .copied()
                .collect();
            let region = region(mode, frames, xfade_ms);
            assert_eq!(
                played(&sample, region, expected.len()),
                heard(&sample, &expected),
                "{mode:?} of {frames} frames, crossfade {xfade_ms} ms"
            );
        }
    }

    #[test]
    fn a_loop_end_written_before_the_fewest_frames_a_loop_holds_ends_that_many_on() {
        use Heard::At;
        assert_eq!(played_loop(0, 10, 0, 1), Some((0, MIN_LOOP_FRAMES)));
        assert_eq!(played_loop(0, 10, 3, 1), Some((3, 3 + MIN_LOOP_FRAMES)));
        let sample = sixteenths(48_000, 10);
        for (mode, looped) in [
            (
                SampleLoopMode::Forward,
                [At(0), At(1), At(0), At(1), At(0), At(1)],
            ),
            (
                SampleLoopMode::PingPong,
                [At(0), At(1), At(0), At(1), At(0), At(1)],
            ),
        ] {
            let region = SamplerRegion {
                loop_mode: mode,
                loop_start: 0,
                loop_end: 1,
                ..SamplerRegion::default()
            };
            assert_eq!(
                played(&sample, region, looped.len()),
                heard(&sample, &looped),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn a_crossfade_of_one_frame_starts_a_forward_pass_a_frame_on_and_blends_a_ping_pong_turn() {
        use Heard::{At, Blend};
        // One millisecond is one frame at 1 kHz. The loop is frames 3 to 8.
        let sample = sixteenths(1_000, 12);
        let region = |loop_mode| SamplerRegion {
            loop_mode,
            loop_start: 3,
            loop_end: 9,
            loop_xfade_ms: 1.0,
            ..SamplerRegion::default()
        };
        let lead = (0..=8).map(At);
        // Forwards, every pass after the first runs from frame 4: the loop repeats every
        // five frames, and its last frame's blend toward frame 3 has no weight.
        let forward: Vec<Heard> = lead
            .clone()
            .chain((4..=8).map(At))
            .chain((4..=8).map(At))
            .collect();
        assert_eq!(
            played(&sample, region(SampleLoopMode::Forward), forward.len()),
            heard(&sample, &forward)
        );
        // Ping-pong, the frame at each turn is blended halfway with the frame beside it in
        // the loop.
        let mut pingpong: Vec<Heard> = lead.take(8).collect();
        pingpong.extend([
            Blend(8, 7, 0.5),
            At(7),
            At(6),
            At(5),
            At(4),
            Blend(3, 4, 0.5),
        ]);
        pingpong.extend([At(4), At(5), At(6), At(7), Blend(8, 7, 0.5)]);
        assert_eq!(
            played(&sample, region(SampleLoopMode::PingPong), pingpong.len()),
            heard(&sample, &pingpong)
        );
    }

    #[test]
    fn a_voice_plays_any_region_and_crossfade_of_any_sample() {
        let ends = [0, 1, 2, 3, 4, 5, usize::MAX - 1, usize::MAX];
        let fades = [0.0, 1.0, 4.0, 1e30, f32::INFINITY, f32::NAN, -1.0];
        for frames in 1..=5 {
            let sample = sixteenths(1_000, frames);
            for mode in [
                SampleLoopMode::Off,
                SampleLoopMode::Forward,
                SampleLoopMode::PingPong,
            ] {
                for (sample_start, sample_end) in ends.iter().flat_map(|a| ends.map(|b| (*a, b))) {
                    for (loop_start, loop_end) in ends.iter().flat_map(|a| ends.map(|b| (*a, b))) {
                        for loop_xfade_ms in fades {
                            let region = SamplerRegion {
                                sample_start,
                                sample_end,
                                loop_mode: mode,
                                loop_start,
                                loop_end,
                                loop_xfade_ms,
                            };
                            let mut cursor = SamplerCursor::new(sample_start, true);
                            for ratio in [1.0, 0.5, 3.0] {
                                for _ in 0..8 {
                                    let out = cursor.step(&sample, region, ratio, 1_000.0);
                                    assert!(out.iter().all(|x| x.is_finite()), "{region:?}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn forward_loop_with_crossfade_smooths_step_discontinuity() {
        // Construct a sample with a sharp jump from +1.0 at loop end to -1.0 at loop start.
        let sr = 10_000_u32;
        let n = 200;
        let mut data = Vec::with_capacity(n);
        for i in 0..n {
            // Ramp from -1.0 to +1.0 across [0..200).
            data.push(-1.0 + 2.0 * (i as f32 / (n - 1) as f32));
        }
        let sample = make_sample(data, None, sr);

        let measure_max_jump = |xfade_ms: f32| -> f64 {
            let region = SamplerRegion {
                sample_start: 0,
                sample_end: n,
                loop_mode: SampleLoopMode::Forward,
                loop_start: 0,
                loop_end: n,
                loop_xfade_ms: xfade_ms,
            };
            let mut cursor = SamplerCursor::new(0, true);
            let mut prev = cursor.step(&sample, region, 1.0, f64::from(sr))[0];
            let mut max_jump = 0.0_f64;
            for _ in 0..(n * 3) {
                let y = cursor.step(&sample, region, 1.0, f64::from(sr))[0];
                max_jump = max_jump.max((y - prev).abs());
                prev = y;
            }
            assert!(cursor.is_playing());
            max_jump
        };

        let raw_jump = measure_max_jump(0.0);
        let xfade_jump = measure_max_jump(5.0); // 50 frames crossfade at 10 kHz
        assert!(
            raw_jump > 1.8,
            "expected sharp discontinuity without xfade, got {raw_jump}"
        );
        assert!(
            xfade_jump < 0.15,
            "expected smooth crossfaded loop boundary, got {xfade_jump}"
        );
    }

    #[test]
    fn pingpong_loop_bounces_continuously_with_crossfade_and_retrigger() {
        let sr = 10_000_u32;
        let n = 120;
        let data: Vec<f32> = (0..n).map(|i| i as f32 / (n - 1) as f32).collect();
        let sample = make_sample(data, None, sr);
        let region = SamplerRegion {
            sample_start: 0,
            sample_end: n,
            loop_mode: SampleLoopMode::PingPong,
            loop_start: 20,
            loop_end: 100,
            loop_xfade_ms: 2.0, // 20 frames
        };
        let mut cursor = SamplerCursor::new(0, true);
        let mut saw_reverse = false;
        let mut saw_forward_again = false;
        for _ in 0..400 {
            let y = cursor.step(&sample, region, 1.0, f64::from(sr));
            assert!(y[0].is_finite() && y[1].is_finite());
            if cursor.pingpong_dir < 0.0 {
                saw_reverse = true;
            } else if saw_reverse && cursor.pingpong_dir > 0.0 {
                saw_forward_again = true;
            }
        }
        assert!(
            saw_reverse && saw_forward_again,
            "expected full ping-pong roundtrip"
        );
        assert!(cursor.pingpong_entered);

        cursor.retrigger(10);
        assert_eq!(cursor.pos, 10.0);
        assert_eq!(cursor.pingpong_dir, 1.0);
        assert!(!cursor.pingpong_entered);
        assert!(cursor.is_playing());
    }

    #[test]
    fn pingpong_note_on_is_click_free_on_initial_forward_pass_with_xfade() {
        // Steep ramp starting at 1.0 so any premature lo-boundary crossfade against
        // (lo + xf) would drop frame 0/1 amplitude by ~50%.
        let sr = 10_000_u32;
        let n = 200;
        let data: Vec<f32> = (0..n).map(|i| 1.0 - (i as f32 / n as f32)).collect();
        let sample = make_sample(data.clone(), None, sr);

        // Case 1: sample_start == loop_start (immediate note-on inside loop)
        let region_at_lo = SamplerRegion {
            sample_start: 0,
            sample_end: n,
            loop_mode: SampleLoopMode::PingPong,
            loop_start: 0,
            loop_end: 160,
            loop_xfade_ms: 4.0, // 40 frames
        };
        let mut c1 = SamplerCursor::new(0, true);
        let y0 = c1.step(&sample, region_at_lo, 1.0, f64::from(sr))[0];
        let y1 = c1.step(&sample, region_at_lo, 1.0, f64::from(sr))[0];
        assert!(
            (y0 - f64::from(data[0])).abs() < 1e-6 && (y1 - f64::from(data[1])).abs() < 1e-6,
            "initial forward pass must not prematurely apply lo crossfade: y0={y0}, y1={y1}"
        );
        assert!(
            !c1.pingpong_entered,
            "pingpong_entered stays false until first bounce at hi"
        );

        // Case 2: sample_start < loop_start entering lo on the initial forward pass
        let region_pre_lo = SamplerRegion {
            sample_start: 0,
            sample_end: n,
            loop_mode: SampleLoopMode::PingPong,
            loop_start: 20,
            loop_end: 160,
            loop_xfade_ms: 4.0,
        };
        let mut c2 = SamplerCursor::new(0, true);
        let mut prev = f64::from(data[0]);
        for (i, &expected) in data.iter().enumerate().take(40) {
            let y = c2.step(&sample, region_pre_lo, 1.0, f64::from(sr))[0];
            assert!(
                (y - f64::from(expected)).abs() < 1e-5,
                "frame {i}: initial pass across lo must stay unblended (got {y}, expected {expected})"
            );
            assert!((y - prev).abs() < 0.02, "frame {i}: click detected");
            prev = y;
        }
        assert!(!c2.pingpong_entered);

        // Advance past first turnaround at hi; pingpong_entered becomes true and lo xfade engages.
        for _ in 0..200 {
            let y = c2.step(&sample, region_pre_lo, 1.0, f64::from(sr))[0];
            assert!(y.is_finite());
        }
        assert!(c2.pingpong_entered);
    }
}
