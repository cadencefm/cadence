//! Pure, zero-allocation sample playback DSP: [`SamplerCursor`] moves a play head through a
//! recording and reads it with [`SampleReader`], supporting One-Shot (`Off`), crossfaded
//! `Forward` looping, and crossfaded `PingPong` looping.

use crate::dsp::math::{sanitize_sample, sanitize_sample_rate};
use crate::dsp::sample_reader::{Fade, Heard, SampleReader};
use crate::sampler::{SampleData, SampleLoopMode};
use std::ops::Range;

/// What a [`SamplerCursor`] plays: the window, its loop, and how it reads between frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SamplerRegion {
    pub sample_start: usize,
    pub sample_end: usize,
    pub loop_mode: SampleLoopMode,
    pub loop_start: usize,
    pub loop_end: usize,
    pub loop_xfade_ms: f32,
    /// Remove treble that would fold back as false tones when the recording plays faster.
    pub anti_alias: bool,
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
            anti_alias: true,
        }
    }
}

/// The recorded frames that `region` plays, as a half-open range of at least one frame.
#[inline]
fn play_bounds(region: SamplerRegion, sample: &SampleData) -> (usize, usize) {
    let start = region.sample_start.min(sample.frames.saturating_sub(1));
    let end = if region.sample_end == 0 {
        sample.frames
    } else {
        region.sample_end.min(sample.frames).max(start + 1)
    };
    (start, end)
}

#[inline]
fn resolve_loop_bounds(
    start: usize,
    end: usize,
    loop_start: usize,
    loop_end: usize,
) -> (usize, usize) {
    let l_start = loop_start.clamp(start, end.saturating_sub(1));
    let l_end = if loop_end == 0 {
        end
    } else {
        loop_end.clamp(l_start + 1, end)
    };
    (l_start, l_end)
}

/// Length of the loop crossfade in recorded frames, at most half the loop.
#[inline]
fn fade_frames(region: SamplerRegion, sample: &SampleData, start: usize, end: usize) -> usize {
    let ms = f64::from(sanitize_sample(region.loop_xfade_ms).max(0.0));
    ((ms * 0.001 * f64::from(sample.sample_rate)) as usize).min((end - start) / 2)
}

/// The order in which a play head meets the recorded frames.
#[derive(Clone, Copy, Debug)]
enum Track {
    /// As recorded. The first and last frames are held beyond the ends of the file.
    Straight,
    /// `body..end` repeats. Its last `fade` frames blend into the `fade` frames before `body`,
    /// so the end arrives where the body begins.
    Forward {
        body: usize,
        end: usize,
        fade: usize,
        looped: bool,
    },
    /// Turns around on `low` and `high`, blending toward the mirrored frames near each.
    PingPong {
        low: usize,
        high: usize,
        fade: usize,
        looped: bool,
    },
}

impl Track {
    /// How the recorded frames in `run` are heard, out of the `frames` in the file.
    #[inline]
    fn heard(self, run: Range<isize>, frames: usize) -> Heard {
        let count = run.len();
        let within = |from: isize, until: isize| run.start >= from && run.end <= until;
        match self {
            Self::Straight if within(0, frames as isize) => Heard::Recorded,
            Self::Straight => Heard::LaidOut,
            Self::Forward {
                body,
                end,
                fade,
                looped,
            } => {
                let (body, end, fade) = (body as isize, end as isize, fade as isize);
                if within(if looped { body } else { 0 }, end - fade) {
                    Heard::Recorded
                } else if within(end - fade, end) {
                    Heard::Faded(joining(body, end, fade, run.start))
                } else {
                    Heard::LaidOut
                }
            }
            Self::PingPong {
                low,
                high,
                fade,
                looped,
            } => {
                let (low, high, fade) = (low as isize, high as isize, fade as isize);
                if within(if looped { low + fade } else { 0 }, high + 1 - fade) {
                    Heard::Recorded
                } else if within(high + 1 - fade, high + 1) {
                    Heard::Faded(turning(high, fade, run.start, count))
                } else if looped && within(low, low + fade) {
                    Heard::Faded(turning(low, -fade, run.start, count))
                } else {
                    Heard::LaidOut
                }
            }
        }
    }

    /// Write what is heard from `first` on. It counts recorded frames past either end of a loop
    /// as if the loop were written out in full.
    #[inline(never)]
    fn lay_out(self, channel: &[f32], first: isize, heard: &mut [f32]) {
        let count = heard.len();
        match self {
            Self::Straight => {
                for (tap, out) in heard.iter_mut().enumerate() {
                    *out = held(channel, first + tap as isize);
                }
            }
            Self::Forward {
                body,
                end,
                fade,
                looped,
            } => {
                let (start, end, fade) = (body as isize, end as isize, fade as isize);
                let period = end - start;
                let fade_from = end - fade;
                let mut at = if looped && first < start {
                    end - 1 - (start - 1 - first) % period
                } else {
                    first
                };
                let (mut tap, mut pass) = (0, None);
                while tap < count {
                    let until = if at < fade_from { fade_from } else { end };
                    let run = ((until - at) as usize).min(count - tap);
                    let out = &mut heard[tap..tap + run];
                    copy_run(channel, at, out);
                    if at >= fade_from {
                        let fade = joining(start, end, fade, at);
                        fade.apply(out, from_frame(channel, fade.partners, run));
                    }
                    tap += run;
                    at = until;
                    if at == end {
                        at = start;
                        if let Some(from) = pass.replace(tap) {
                            repeat(heard, from, tap);
                            return;
                        }
                    }
                }
            }
            Self::PingPong {
                low,
                high,
                fade,
                mut looped,
            } => {
                let (low, high, fade) = (low as isize, high as isize, fade as isize);
                let span = high - low;
                if span == 0 {
                    heard.fill(held(channel, low));
                    return;
                }
                let along = if looped || first > high {
                    (first - low).rem_euclid(2 * span)
                } else {
                    first - low
                };
                let mut rising = along <= span;
                let mut at = low + if rising { along } else { 2 * span - along };
                let (mut tap, mut pass) = (0, None);
                while tap < count {
                    // Frames `from..until` are all plain, or all blend toward one turning point.
                    let (from, until, turn) = if at > high - fade {
                        (high - fade + 1, high + 1, Some((high, fade)))
                    } else if looped && at < low + fade {
                        (low, low + fade, Some((low, -fade)))
                    } else if looped {
                        (low + fade, high - fade + 1, None)
                    } else {
                        (at, high - fade + 1, None)
                    };
                    let left = (count - tap) as isize;
                    let (from, until) = if rising {
                        (at, until.min(at + left))
                    } else {
                        (from.max(low + 1).max(at + 1 - left), at + 1)
                    };
                    let run = (until - from) as usize;
                    let out = &mut heard[tap..tap + run];
                    copy_run(channel, from, out);
                    if let Some((turn, reach)) = turn {
                        let fade = turning(turn, reach, from, run);
                        fade.apply(out, from_frame(channel, fade.partners, run));
                    }
                    if !rising {
                        out.reverse();
                    }
                    tap += run;
                    at = if rising { until } else { from - 1 };
                    if rising && at > high {
                        looped = true;
                        rising = span == 1;
                        at = if rising { low } else { high - 1 };
                    } else if !rising && at == low {
                        rising = true;
                    }
                    if rising && at == low {
                        if let Some(from) = pass.replace(tap) {
                            repeat(heard, from, tap);
                            return;
                        }
                    }
                }
            }
        }
    }
}

/// A recorded frame, or the nearest one when `index` lies outside the file.
#[inline]
fn held(channel: &[f32], index: isize) -> f32 {
    let last = channel.len().saturating_sub(1);
    channel
        .get((index.max(0) as usize).min(last))
        .copied()
        .unwrap_or(0.0)
}

/// The `count` recorded frames from `at` on, or none if the recording doesn't hold them all.
#[inline]
fn from_frame(channel: &[f32], at: isize, count: usize) -> &[f32] {
    let at = at.max(0) as usize;
    channel.get(at..at + count).unwrap_or_default()
}

/// Copy the frames from `at` on, holding the first one before the file starts.
#[inline]
fn copy_run(channel: &[f32], at: isize, out: &mut [f32]) {
    let early = (at.min(0).unsigned_abs()).min(out.len());
    let (before, recorded) = out.split_at_mut(early);
    before.fill(held(channel, 0));
    let frames = from_frame(channel, at, recorded.len());
    for (out, frame) in recorded.iter_mut().zip(frames) {
        *out = *frame;
    }
}

/// The crossfade that joins the end of a loop to its beginning, for the frames from `at` on. They
/// take more and more of the frames one pass earlier.
#[inline]
fn joining(body: isize, end: isize, fade: isize, at: isize) -> Fade {
    let step = 1.0 / fade as f32;
    Fade {
        partners: at - (end - body),
        mirrored: false,
        share: (at - (end - fade)) as f32 * step,
        step,
    }
}

/// The crossfade around a turning point, for `count` frames from `at` on. Each blends with the
/// frame as far on the other side of the middle of the fade. `reach` is the length of the fade,
/// negative above the turning point.
#[inline]
fn turning(turn: isize, reach: isize, at: isize, count: usize) -> Fade {
    let step = 0.5 / reach as f32;
    Fade {
        partners: 2 * turn - reach - (at + count as isize) + 1,
        mirrored: true,
        share: 0.5 + (at - turn) as f32 * step,
        step,
    }
}

/// Fill the rest of `heard` with the pass it holds at `from..until`.
#[inline]
fn repeat(heard: &mut [f32], from: usize, until: usize) {
    let mut written = until;
    while written < heard.len() {
        let run = (written - from).min(heard.len() - written);
        heard.copy_within(from..from + run, written);
        written += run;
    }
}

/// Gain that brings the last 1.5 ms of a one-shot down to silence, so a cut through a loud sound
/// doesn't click. A hit shorter than 3 ms fades over its second half, which leaves its attack whole.
#[inline]
fn end_fade(pos: f64, start: usize, end: usize, step_ratio: f64, sample_rate: f64) -> f64 {
    const FADE_SECONDS: f64 = 0.0015;
    let end = end as f64;
    let half = (end - start as f64) * 0.5 / step_ratio;
    let remaining = (end - pos) / step_ratio;
    (remaining / half.min(FADE_SECONDS * sample_rate)).clamp(0.0, 1.0)
}

/// Zero-allocation sample playback cursor supporting One-Shot (`Off`) with a short
/// click-free fade at the end of the region, crossfaded `Forward` looping, and
/// crossfaded `PingPong` looping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SamplerCursor {
    pos: f64,
    pingpong_dir: f64,
    /// The play head has reached the end of the loop at least once.
    looped: bool,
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
            looped: false,
            playing,
        }
    }

    #[inline]
    pub fn retrigger(&mut self, sample_start: usize) {
        self.pos = sample_start as f64;
        self.pingpong_dir = 1.0;
        self.looped = false;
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

    /// Frames until the recording runs out, if it goes on playing at `step_ratio`. Infinite when it
    /// loops.
    pub fn frames_left(self, sample: &SampleData, region: SamplerRegion, step_ratio: f64) -> f64 {
        if !self.playing || sample.frames == 0 {
            return 0.0;
        }
        if region.loop_mode != SampleLoopMode::Off || step_ratio.is_nan() || step_ratio <= 0.0 {
            return f64::INFINITY;
        }
        let (_, end) = play_bounds(region, sample);
        ((end as f64 - self.pos) / step_ratio).max(0.0)
    }

    /// Read the stereo frame at the playback head, then advance it by `step_ratio` source frames.
    #[inline]
    pub fn step(
        &mut self,
        reader: &SampleReader,
        sample: &SampleData,
        region: SamplerRegion,
        step_ratio: f64,
        sample_rate: f64,
    ) -> [f64; 2] {
        if !self.playing || sample.frames == 0 || !self.pos.is_finite() {
            self.playing = false;
            return [0.0, 0.0];
        }
        let step_ratio = if step_ratio.is_finite() {
            step_ratio.max(0.0)
        } else {
            0.0
        };
        let sr = sanitize_sample_rate(sample_rate);
        let (start, end) = play_bounds(region, sample);

        let hear = |pos: f64, track: Track| {
            let heard = |run| track.heard(run, sample.frames);
            let lay_out = |channel: &[f32], first, heard: &mut [f32]| {
                track.lay_out(channel, first, heard);
            };
            reader.read(sample, pos, step_ratio, region.anti_alias, heard, lay_out)
        };

        match region.loop_mode {
            SampleLoopMode::Off => {
                if self.pos >= end as f64 {
                    self.playing = false;
                    return [0.0, 0.0];
                }
                let raw = hear(self.pos, Track::Straight);
                let tail = end_fade(self.pos, start, end, step_ratio.max(1e-6), sr);
                self.pos += step_ratio;
                [raw[0] * tail, raw[1] * tail]
            }
            SampleLoopMode::Forward => {
                let (l_start, l_end) =
                    resolve_loop_bounds(start, end, region.loop_start, region.loop_end);
                let fade = fade_frames(region, sample, l_start, l_end);
                let body = l_start + fade;
                if self.pos >= l_end as f64 {
                    self.pos = body as f64 + (self.pos - l_end as f64) % (l_end - body) as f64;
                    self.looped = true;
                }
                let out = hear(
                    self.pos,
                    Track::Forward {
                        body,
                        end: l_end,
                        fade,
                        looped: self.looped,
                    },
                );
                self.pos += step_ratio;
                out
            }
            SampleLoopMode::PingPong => {
                let (l_start, l_end) =
                    resolve_loop_bounds(start, end, region.loop_start, region.loop_end);
                let high = (l_end - 1).max(l_start);
                let (lo, hi) = (l_start as f64, high as f64);
                let out = hear(
                    self.pos,
                    Track::PingPong {
                        low: l_start,
                        high,
                        fade: fade_frames(region, sample, l_start, l_end),
                        looped: self.looped,
                    },
                );
                self.pos += step_ratio * self.pingpong_dir;
                if hi <= lo {
                    self.pos = lo;
                } else if self.pos > hi || (self.pos < lo && self.pingpong_dir < 0.0) {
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
                    self.looped = true;
                }
                out
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::math::hermite4_f64;
    use crate::dsp::sample_reader::TAPS;
    use crate::sampler::SampleMetadata;
    use std::path::PathBuf;

    fn make_sample(left: Vec<f32>, right: Option<Vec<f32>>, sample_rate: u32) -> SampleData {
        let frames = left.len();
        let channels = if right.is_some() { 2 } else { 1 };
        SampleData {
            path_label: "synthetic".into(),
            resolved_path: PathBuf::from("synthetic.wav"),
            name: "synthetic".into(),
            sample_rate,
            channels,
            frames,
            left: left.into_boxed_slice(),
            right: right.map(Vec::into_boxed_slice),
            peaks: Box::new([]),
            meta: SampleMetadata::default(),
        }
    }

    /// Every frame a play head reads from the start of `region` until it stops, up to `count`.
    fn listen(
        sample: &SampleData,
        region: SamplerRegion,
        step_ratio: f64,
        count: usize,
    ) -> Vec<f64> {
        let mut cursor = SamplerCursor::new(region.sample_start, true);
        let next = || {
            let y = cursor.step(SampleReader::shared(), sample, region, step_ratio, 48_000.0)[0];
            cursor.is_playing().then_some(y)
        };
        std::iter::from_fn(next).take(count).collect()
    }

    fn noise(frames: usize) -> Vec<f32> {
        let mut rng = crate::dsp::XorShift32::new(7);
        (0..frames)
            .map(|_| (rng.next_bipolar_f64() * 0.5) as f32)
            .collect()
    }

    fn tone(hz: f64, rate: u32, frames: usize) -> SampleData {
        let w = std::f64::consts::TAU * hz / f64::from(rate);
        let wave = (0..frames).map(|i| (0.5 * (w * i as f64).sin()) as f32);
        make_sample(wave.collect(), None, rate)
    }

    /// Level of `hz` in audio at 48 kHz, in dB below the 0.5 peak of [`tone`].
    fn level_db(heard: &[f64], hz: f64) -> f64 {
        let w = std::f64::consts::TAU * hz / 48_000.0;
        let turn = std::f64::consts::TAU / heard.len() as f64;
        let (mut re, mut im, mut gain) = (0.0, 0.0, 0.0);
        for (i, y) in heard.iter().enumerate() {
            let window = 0.5 - 0.5 * (turn * i as f64).cos();
            re += window * y * (w * i as f64).cos();
            im += window * y * (w * i as f64).sin();
            gain += window * 0.5;
        }
        20.0 * (2.0 * re.hypot(im) / gain).max(1e-9).log10()
    }

    #[test]
    fn a_recording_at_its_own_speed_is_heard_exactly() {
        let wave = noise(400);
        let sample = make_sample(wave.clone(), None, 48_000);
        for anti_alias in [true, false] {
            let region = SamplerRegion {
                anti_alias,
                ..SamplerRegion::default()
            };
            let heard = listen(&sample, region, 1.0, 300);
            assert!(heard.iter().zip(&wave).all(|(y, x)| *y == f64::from(*x)));
        }
    }

    #[test]
    fn without_anti_aliasing_treble_folds_back_through_the_nearest_four_frames() {
        let raw = SamplerRegion {
            anti_alias: false,
            ..SamplerRegion::default()
        };
        // An octave up, 17 kHz would be 34 kHz. It is heard at 14 kHz instead, nearly as loud.
        let heard = listen(&tone(17_000.0, 48_000, 9_000), raw, 2.0, 4_100);
        assert!(level_db(&heard[100..], 14_000.0) > -1.0);

        let wave = noise(400);
        let sample = make_sample(wave.clone(), None, 48_000);
        for (i, y) in listen(&sample, raw, 1.3, 200)
            .into_iter()
            .enumerate()
            .skip(1)
        {
            let pos = i as f64 * 1.3;
            let at = pos as usize;
            let near = |frame: usize| f64::from(wave[frame]);
            let curve = hermite4_f64(
                near(at - 1),
                near(at),
                near(at + 1),
                near(at + 2),
                pos.fract(),
            );
            assert!((y - curve).abs() < 1e-9, "frame {i}: {y} for {curve}");
        }
    }

    #[test]
    fn treble_survives_a_change_of_speed_and_nothing_folds_back() {
        let octaves_up = [
            (44_100, 0.0, 18_000.0),
            (48_000, 1.0, 18_000.0),
            (48_000, 2.0, 14_000.0),
        ];
        for (rate, octaves, treble) in octaves_up {
            let ratio = f64::from(rate) / 48_000.0 * 2.0_f64.powf(octaves);
            let speed = 2.0_f64.powf(octaves);
            let frames = (4_200.0 * ratio) as usize + 200;
            let kept = tone(treble / speed, rate, frames);
            let heard = listen(&kept, SamplerRegion::default(), ratio, 4_100);
            let level = level_db(&heard[100..], treble);
            assert!(
                level.abs() < 0.5,
                "{treble} Hz, {octaves} up: {level:+.2} dB"
            );
            if octaves > 0.0 {
                // Heard at 34 kHz, which 48 kHz audio can only play as 14 kHz.
                let lost = tone(34_000.0 / speed, rate, frames);
                let heard = listen(&lost, SamplerRegion::default(), ratio, 4_100);
                let level = level_db(&heard[100..], 14_000.0);
                assert!(level < -70.0, "false tone, {octaves} up: {level:+.1} dB");
            }
        }
    }

    /// A loop is heard as if its passes were written out one after another.
    #[test]
    fn a_loop_sounds_like_its_passes_written_out() {
        for (start, len) in [(130, 201), (130, 64), (40, 33), (9, 7), (0, 3), (5, 2)] {
            for fade in [0, 1, len / 8, len / 2] {
                for anti_alias in [true, false] {
                    compare_with_written_out(start, start + len, fade, anti_alias);
                }
            }
        }
    }

    #[test]
    fn a_loop_of_one_frame_holds_it() {
        let wave = noise(90);
        let sample = make_sample(wave.clone(), None, 48_000);
        for loop_mode in [SampleLoopMode::Forward, SampleLoopMode::PingPong] {
            let region = SamplerRegion {
                loop_mode,
                loop_start: 50,
                loop_end: 51,
                ..SamplerRegion::default()
            };
            let heard = listen(&sample, region, 1.3, 400);
            assert_eq!(heard.len(), 400);
            for y in &heard[100..] {
                assert!((y - f64::from(wave[50])).abs() < 1e-5, "{loop_mode:?}: {y}");
            }
        }
    }

    fn compare_with_written_out(start: usize, end: usize, fade: usize, anti_alias: bool) {
        let wave = noise(end + 90);
        let blend = |a: f32, b: f32, share: f32| a + share * (b - a);
        let mut forward = wave[..end].to_vec();
        for i in 0..fade {
            let at = end - fade + i;
            forward[at] = blend(wave[at], wave[start + i], i as f32 / fade as f32);
        }
        let pass = forward[start + fade..].to_vec();
        while forward.len() < 3_000 {
            forward.extend(&pass);
        }

        let near = |edge: usize, at: usize| fade.saturating_sub(edge.abs_diff(at));
        let turned = |at: usize, first: bool| {
            let (high, low) = (near(end - 1, at), near(start, at));
            let share = |n: usize| 0.5 * n as f32 / fade as f32;
            if high > 0 {
                blend(wave[at], wave[end - 1 - high], share(high))
            } else if low > 0 && !first {
                blend(wave[at], wave[start + low], share(low))
            } else {
                wave[at]
            }
        };
        let mut there_and_back: Vec<f32> = (0..end).map(|at| turned(at, true)).collect();
        while there_and_back.len() < 3_000 {
            there_and_back.extend((start..end - 1).rev().map(|at| turned(at, false)));
            there_and_back.extend((start + 1..end).map(|at| turned(at, false)));
        }

        for (loop_mode, written) in [
            (SampleLoopMode::Forward, forward),
            (SampleLoopMode::PingPong, there_and_back),
        ] {
            let sample = make_sample(wave.clone(), None, 48_000);
            let written = make_sample(written, None, 48_000);
            let region = SamplerRegion {
                loop_mode,
                loop_start: start,
                loop_end: end,
                loop_xfade_ms: fade as f32 / 48.0 + 0.001,
                anti_alias,
                ..SamplerRegion::default()
            };
            let in_full = SamplerRegion {
                anti_alias,
                ..SamplerRegion::default()
            };
            for step_ratio in [0.37, 1.0, 1.31, 2.0, 5.3] {
                let count = (1_300.0 / step_ratio) as usize;
                let looped = listen(&sample, region, step_ratio, count);
                let straight = listen(&written, in_full, step_ratio, count);
                assert_eq!(looped.len(), count);
                // A blend can reach back over the first pass of a short loop, which has no fade
                // where the loop begins.
                let settled = if end - start < TAPS {
                    ((start + 4 * TAPS) as f64 / step_ratio) as usize
                } else {
                    0
                };
                for i in settled..count {
                    let (a, b) = (looped[i], straight[i]);
                    assert!(
                        (a - b).abs() < 1e-4,
                        "{loop_mode:?} {start}..{end}, fade {fade}, speed {step_ratio}, frame {i}: \
                         {a} for {b}"
                    );
                }
            }
        }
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
            let y = cursor.step(SampleReader::shared(), &sample, region, 1.0, sr);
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
        assert_eq!(
            cursor.step(SampleReader::shared(), &sample, region, 1.0, sr),
            [0.0, 0.0]
        );
    }

    /// Play a one-shot of `sample[start..end]` to its end.
    fn play(sample: &SampleData, start: usize, end: usize, step_ratio: f64) -> Vec<f64> {
        let region = SamplerRegion {
            sample_start: start,
            sample_end: end,
            ..SamplerRegion::default()
        };
        let mut cursor = SamplerCursor::new(start, true);
        let next = || {
            let y = cursor.step(SampleReader::shared(), sample, region, step_ratio, 48_000.0)[0];
            cursor.is_playing().then_some(y)
        };
        std::iter::from_fn(next).collect()
    }

    #[test]
    fn a_one_shot_knows_how_long_it_has_left_and_a_loop_never_runs_out() {
        let sample = tone(220.0, 48_000, 2_000);
        let region = |sample_start, sample_end, loop_mode| SamplerRegion {
            sample_start,
            sample_end,
            loop_mode,
            ..SamplerRegion::default()
        };
        for (start, end) in [(0, 0), (300, 1_500), (1_990, 0)] {
            for step_ratio in [0.37, 1.0, 2.9] {
                for elapsed in [0, 150] {
                    let region = region(start, end, SampleLoopMode::Off);
                    let mut cursor = SamplerCursor::new(start, true);
                    let step = |cursor: &mut SamplerCursor| {
                        cursor.step(
                            SampleReader::shared(),
                            &sample,
                            region,
                            step_ratio,
                            48_000.0,
                        );
                    };
                    for _ in 0..elapsed {
                        step(&mut cursor);
                    }
                    let promised = cursor.frames_left(&sample, region, step_ratio);
                    // The call that finds the recording over plays nothing.
                    let mut took = -1;
                    while cursor.is_playing() {
                        step(&mut cursor);
                        took += 1;
                    }
                    assert!(
                        (promised - f64::from(took)).abs() <= 1.0,
                        "{start}..{end} at {step_ratio} after {elapsed}: \
                         promised {promised}, took {took}"
                    );
                }
            }
        }
        for mode in [SampleLoopMode::Forward, SampleLoopMode::PingPong] {
            let cursor = SamplerCursor::new(0, true);
            let left = cursor.frames_left(&sample, region(0, 0, mode), 1.0);
            assert_eq!(left, f64::INFINITY, "{mode:?}");
        }
    }

    #[test]
    fn a_hit_keeps_its_attack_however_short_it_is_cropped() {
        let mut hit = vec![0.0; 480];
        hit[100] = 0.5;
        let sample = make_sample(hit, None, 48_000);
        for frames in [1, 2, 16, 72, 144, 300] {
            let heard = play(&sample, 100, 100 + frames, 1.0);
            assert_eq!(heard.len(), frames);
            assert_eq!(heard[0], 0.5, "cropped to {frames} frames");
        }
    }

    #[test]
    fn a_cut_through_a_loud_sound_fades_only_at_its_end_and_without_a_jump() {
        let sample = make_sample(vec![0.8; 4_800], None, 48_000);
        let cuts = [
            (4_800, 1.0),
            (4_800, 4.0),
            (4_800, 0.5),
            (96, 1.0),
            (96, 4.0),
        ];
        for (frames, step_ratio) in cuts {
            let heard = play(&sample, 0, frames, step_ratio);
            let out = frames as f64 / step_ratio;
            let gentlest = 0.8 / (out * 0.5).min(72.0);
            let jumps = heard.windows(2).map(|pair| (pair[1] - pair[0]).abs());
            assert!(jumps.fold(0.0, f64::max) <= gentlest * 1.001);
            assert!(*heard.last().unwrap() <= gentlest * 1.001);
            let whole = heard.len() - (out * 0.5).min(72.0) as usize;
            assert!(heard[..whole].iter().all(|y| (y - 0.8).abs() < 1e-6));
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
                ..SamplerRegion::default()
            };
            let mut cursor = SamplerCursor::new(0, true);
            let mut prev =
                cursor.step(SampleReader::shared(), &sample, region, 1.0, f64::from(sr))[0];
            let mut max_jump = 0.0_f64;
            for _ in 0..(n * 3) {
                let y = cursor.step(SampleReader::shared(), &sample, region, 1.0, f64::from(sr))[0];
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
            ..SamplerRegion::default()
        };
        let mut cursor = SamplerCursor::new(0, true);
        let mut saw_reverse = false;
        let mut saw_forward_again = false;
        for _ in 0..400 {
            let y = cursor.step(SampleReader::shared(), &sample, region, 1.0, f64::from(sr));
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
        assert!(cursor.looped);

        cursor.retrigger(10);
        assert_eq!(cursor.pos, 10.0);
        assert_eq!(cursor.pingpong_dir, 1.0);
        assert!(!cursor.looped);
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
            ..SamplerRegion::default()
        };
        let mut c1 = SamplerCursor::new(0, true);
        let y0 = c1.step(
            SampleReader::shared(),
            &sample,
            region_at_lo,
            1.0,
            f64::from(sr),
        )[0];
        let y1 = c1.step(
            SampleReader::shared(),
            &sample,
            region_at_lo,
            1.0,
            f64::from(sr),
        )[0];
        assert!(
            (y0 - f64::from(data[0])).abs() < 1e-6 && (y1 - f64::from(data[1])).abs() < 1e-6,
            "initial forward pass must not prematurely apply lo crossfade: y0={y0}, y1={y1}"
        );
        assert!(!c1.looped, "looped stays false until first bounce at hi");

        // Case 2: sample_start < loop_start entering lo on the initial forward pass
        let region_pre_lo = SamplerRegion {
            sample_start: 0,
            sample_end: n,
            loop_mode: SampleLoopMode::PingPong,
            loop_start: 20,
            loop_end: 160,
            loop_xfade_ms: 4.0,
            ..SamplerRegion::default()
        };
        let mut c2 = SamplerCursor::new(0, true);
        let mut prev = f64::from(data[0]);
        for (i, &expected) in data.iter().enumerate().take(40) {
            let y = c2.step(
                SampleReader::shared(),
                &sample,
                region_pre_lo,
                1.0,
                f64::from(sr),
            )[0];
            assert!(
                (y - f64::from(expected)).abs() < 1e-5,
                "frame {i}: initial pass across lo must stay unblended (got {y}, expected {expected})"
            );
            assert!((y - prev).abs() < 0.02, "frame {i}: click detected");
            prev = y;
        }
        assert!(!c2.looped);

        // Advance past first turnaround at hi; looped becomes true and lo xfade engages.
        for _ in 0..200 {
            let y = c2.step(
                SampleReader::shared(),
                &sample,
                region_pre_lo,
                1.0,
                f64::from(sr),
            )[0];
            assert!(y.is_finite());
        }
        assert!(c2.looped);
    }
}
