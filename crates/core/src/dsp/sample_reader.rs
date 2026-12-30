//! Band-limited reading of recorded audio at any speed.
//!
//! Each output frame is a weighted blend of the [`TAPS`] recorded frames around the play head.
//! Reading faster than the recording was made would fold its treble back down as false tones,
//! so the blend keeps less treble as the speed rises. The blend always spans the same number of
//! frames, so a note costs the same at every pitch.
use crate::dsp::math::{hermite4_f64, sanitize_sample_f64};
use crate::sampler::SampleData;
use std::f64::consts::PI;
use std::ops::Range;
use std::sync::LazyLock;

/// Recorded frames blended into one output frame.
pub(super) const TAPS: usize = 64;
/// Positions between two recorded frames with their own weights. Others are interpolated.
const PHASES: usize = 256;
/// Each octave of speed is split into `1 << SPEED_BITS` steps with their own cutoff.
const SPEED_BITS: u32 = 3;
/// Beyond this many octaves the blend is as dark as it gets.
const SPEED_OCTAVES: usize = 5;
const SPEEDS: usize = (SPEED_OCTAVES << SPEED_BITS) + 1;
/// Kaiser window shape: false tones land about 77 dB down once the cutoff has room to fall.
const WINDOW_BETA: f64 = 7.5;

/// One value for each frame in a blend: its weight, or what one channel recorded there.
type Taps = [f32; TAPS];

/// How the frames around the play head are heard.
#[derive(Clone, Copy, Debug)]
pub(super) enum Heard {
    /// As recorded, so they are read in place.
    Recorded,
    /// All inside one crossfade, so they are blended with their partners.
    Faded(Fade),
    /// Across the edge of a crossfade or the end of a pass, so they are written out first.
    LaidOut,
}

/// A crossfade between the frames of a run and their partners elsewhere in the recording.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fade {
    /// The first recorded frame that the run blends with.
    pub partners: isize,
    /// The partners are heard backwards: the first frame of the run blends with the last one.
    pub mirrored: bool,
    /// How much of its partner the first frame takes, and how much more each one after it.
    pub share: f32,
    pub step: f32,
}

impl Fade {
    /// Blend a run with its partners, given in recorded order.
    #[inline]
    pub(super) fn apply(self, run: &mut [f32], partners: &[f32]) {
        // A mirrored run turns around to meet its partners in order, and back again afterwards.
        if self.mirrored {
            run.reverse();
        }
        let last = run.len().saturating_sub(1) as u16;
        for (i, (out, partner)) in run.iter_mut().zip(partners).enumerate() {
            let at = if self.mirrored {
                last - i as u16
            } else {
                i as u16
            };
            *out += (self.share + f32::from(at) * self.step) * (partner - *out);
        }
        if self.mirrored {
            run.reverse();
        }
    }
}

/// The weights every voice reads recordings through.
#[derive(Debug)]
pub struct SampleReader {
    /// `PHASES + 1` rows for each speed step.
    rows: Box<[Taps]>,
}

static SHARED: LazyLock<SampleReader> = LazyLock::new(SampleReader::build);

impl SampleReader {
    /// The table shared by the whole program. The first call builds it, which allocates, so a
    /// voice takes it when it is made and keeps it.
    pub fn shared() -> &'static Self {
        &SHARED
    }

    fn build() -> Self {
        let mut rows = Vec::with_capacity(SPEEDS * (PHASES + 1));
        for step in 0..SPEEDS {
            let cutoff = cutoff_at(speed_of(step));
            rows.extend((0..=PHASES).map(|phase| weights(cutoff, phase as f64 / PHASES as f64)));
        }
        Self {
            rows: rows.into_boxed_slice(),
        }
    }

    /// Read `sample` at `pos`. `heard` says how the frames in a range are heard. Where that takes
    /// more than one step, `lay_out` writes the frames one channel is heard in, starting from the
    /// frame it is given.
    ///
    /// Without `anti_alias`, a curve through the four nearest frames is read instead. It is
    /// duller between frames and lets treble fold back, which gives pitched samples their grit.
    #[inline]
    pub(super) fn read(
        &self,
        sample: &SampleData,
        pos: f64,
        step_ratio: f64,
        anti_alias: bool,
        heard: impl Fn(Range<isize>) -> Heard,
        lay_out: impl Fn(&[f32], isize, &mut [f32]),
    ) -> [f64; 2] {
        if anti_alias {
            read_around(sample, pos, heard, lay_out, |taps, between| {
                self.blend(taps, between, step_ratio)
            })
        } else {
            read_around(sample, pos, heard, lay_out, curve)
        }
    }

    #[inline]
    fn blend(&self, taps: [&Taps; 2], between: f64, step_ratio: f64) -> [f64; 2] {
        // At the recording's own speed, between no two frames, there is nothing to filter.
        if step_ratio == 1.0 && between == 0.0 {
            return taps.map(|taps| f64::from(taps[lead(TAPS)]));
        }
        let phase = between * PHASES as f64;
        let row = (phase as usize).min(PHASES - 1);
        let mix = (phase - row as f64) as f32;
        let at = speed_step(step_ratio) * (PHASES + 1) + row;
        weigh([&self.rows[at], &self.rows[at + 1]], mix, taps)
            .map(|sums| sanitize_sample_f64(f64::from(sums.iter().sum::<f32>())))
    }
}

/// Blend the `N` frames around `pos` in each channel.
#[inline]
fn read_around<const N: usize>(
    sample: &SampleData,
    pos: f64,
    heard: impl Fn(Range<isize>) -> Heard,
    lay_out: impl Fn(&[f32], isize, &mut [f32]),
    blend: impl Fn([&[f32; N]; 2], f64) -> [f64; 2],
) -> [f64; 2] {
    let base = pos.floor();
    let between = pos - base;
    let first = base as isize - lead(N) as isize;
    let in_place = |first: isize| {
        let right = sample.right.as_deref().unwrap_or(&sample.left);
        Some([frames_at(&sample.left, first)?, frames_at(right, first)?])
    };
    match heard(first..first + N as isize) {
        Heard::Recorded => {
            if let Some(taps) = in_place(first) {
                return blend(taps, between);
            }
        }
        Heard::Faded(fade) => {
            if let (Some(taps), Some(partners)) = (in_place(first), in_place(fade.partners)) {
                return read_faded(taps, partners, fade, between, blend);
            }
        }
        Heard::LaidOut => {}
    }
    read_laid_out(sample, first, between, lay_out, blend)
}

/// Kept apart, like [`read_laid_out`], so that reading in place never pays for its space.
#[inline(never)]
fn read_faded<const N: usize>(
    taps: [&[f32; N]; 2],
    partners: [&[f32; N]; 2],
    fade: Fade,
    between: f64,
    blend: impl Fn([&[f32; N]; 2], f64) -> [f64; 2],
) -> [f64; 2] {
    let [mut left, mut right] = taps.map(|taps| *taps);
    fade.apply(&mut left, partners[0]);
    fade.apply(&mut right, partners[1]);
    blend([&left, &right], between)
}

/// Kept apart so that reading in place never pays for the space the frames are laid out in.
#[inline(never)]
fn read_laid_out<const N: usize>(
    sample: &SampleData,
    first: isize,
    between: f64,
    lay_out: impl Fn(&[f32], isize, &mut [f32]),
    blend: impl Fn([&[f32; N]; 2], f64) -> [f64; 2],
) -> [f64; 2] {
    let mut left = [0.0; N];
    lay_out(&sample.left, first, &mut left);
    let Some(channel) = &sample.right else {
        return blend([&left, &left], between);
    };
    let mut right = [0.0; N];
    lay_out(channel, first, &mut right);
    blend([&left, &right], between)
}

/// Recorded frames before the play head that take part in a blend of `taps` frames.
const fn lead(taps: usize) -> usize {
    taps / 2 - 1
}

/// The curve through four neighboring frames, `between` the middle two.
#[inline]
fn curve(taps: [&[f32; 4]; 2], between: f64) -> [f64; 2] {
    taps.map(|taps| {
        let [before, from, to, after] = taps.map(f64::from);
        sanitize_sample_f64(hermite4_f64(before, from, to, after, between))
    })
}

/// Weigh both channels, in eight sums each. Kept apart from the final additions so the compiler
/// adds eight frames of one channel at once, where it would otherwise pair up the channels.
#[inline(never)]
fn weigh([low, high]: [&Taps; 2], mix: f32, [left, right]: [&Taps; 2]) -> [[f32; 8]; 2] {
    let (mut l, mut r) = ([0.0; 8], [0.0; 8]);
    let weights = eights(low).zip(eights(high));
    for ((low, high), (left, right)) in weights.zip(eights(left).zip(eights(right))) {
        for i in 0..8 {
            let weight = low[i] + mix * (high[i] - low[i]);
            l[i] += weight * left[i];
            r[i] += weight * right[i];
        }
    }
    [l, r]
}

#[inline]
fn eights(taps: &Taps) -> impl Iterator<Item = &[f32; 8]> {
    taps.as_chunks().0.iter()
}

#[inline]
fn frames_at<const N: usize>(channel: &[f32], first: isize) -> Option<&[f32; N]> {
    channel.get(usize::try_from(first).ok()?..)?.first_chunk()
}

/// The first step at or above `step_ratio`, so its cutoff is never too high. Steps are even
/// within an octave, which lets the exponent and top bits of the ratio name them directly.
#[inline]
fn speed_step(step_ratio: f64) -> usize {
    const SHIFT: u32 = f64::MANTISSA_DIGITS - 1 - SPEED_BITS;
    if step_ratio > 1.0 {
        let below = (step_ratio.to_bits() - 1) >> SHIFT;
        ((below - (1.0_f64.to_bits() >> SHIFT)) as usize + 1).min(SPEEDS - 1)
    } else {
        0
    }
}

fn speed_of(step: usize) -> f64 {
    let steps = 1 << SPEED_BITS;
    (1_u64 << (step / steps)) as f64 * (1.0 + (step % steps) as f64 / steps as f64)
}

/// Highest frequency kept at `speed`, as a share of what the recording can hold. The filter needs
/// room to fall, and that room is most of what is left at high speeds. Half the band is kept there,
/// which trades a little foldback for treble.
fn cutoff_at(speed: f64) -> f64 {
    let fall = (WINDOW_BETA / 0.1102 + 0.7) / (2.285 * PI * TAPS as f64);
    (1.0 / speed - 0.31 * fall).max(0.5 / speed)
}

/// Kaiser-windowed sinc centered `between` two recorded frames, with unity gain at 0 Hz.
fn weights(cutoff: f64, between: f64) -> Taps {
    let half = TAPS as f64 / 2.0;
    let raw: [f64; TAPS] = std::array::from_fn(|tap| {
        let x = tap as f64 - lead(TAPS) as f64 - between;
        let edge = 1.0 - (x / half).powi(2);
        if edge <= 0.0 {
            return 0.0;
        }
        let arg = PI * cutoff * x;
        let sinc = if arg.abs() < 1e-9 {
            1.0
        } else {
            arg.sin() / arg
        };
        sinc * bessel_i0(WINDOW_BETA * edge.sqrt())
    });
    let gain = raw.iter().sum::<f64>().recip();
    raw.map(|w| (w * gain) as f32)
}

/// Zeroth-order modified Bessel function, which shapes the Kaiser window.
fn bessel_i0(x: f64) -> f64 {
    let quarter = x * x * 0.25;
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-12 {
        term *= quarter / (k * k);
        sum += term;
        k += 1.0;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_speed_uses_the_nearest_cutoff_that_is_low_enough() {
        for step in 0..SPEEDS {
            let speed = speed_of(step);
            assert_eq!(speed_step(speed), step);
            if step + 1 < SPEEDS {
                assert_eq!(speed_step(speed * 1.000_001), step + 1);
            }
        }
        for slow in [0.0, 0.5, 1.0, f64::NAN] {
            assert_eq!(speed_step(slow), 0);
        }
        assert_eq!(speed_step(1e9), SPEEDS - 1);
    }
}
