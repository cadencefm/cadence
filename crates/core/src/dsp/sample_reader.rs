//! Band-limited reading of recorded audio at any speed.
//!
//! Each output frame is a weighted blend of the [`TAPS`] recorded frames around the play head.
//! Reading faster than the recording was made would fold its treble back down as false tones,
//! so the blend keeps less treble as the speed rises. The blend always spans the same number of
//! frames, so a note costs the same at every pitch.
use crate::dsp::math::sanitize_sample_f64;
use crate::sampler::SampleData;
use std::f64::consts::PI;
use std::ops::Range;
use std::sync::LazyLock;

/// Recorded frames blended into one output frame.
pub(super) const TAPS: usize = 64;
/// Recorded frames before the play head that take part in the blend.
const LEAD: isize = TAPS as isize / 2 - 1;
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
pub(super) type Taps = [f32; TAPS];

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

    /// Blend the frames around `pos`. Frames inside `plain` are heard as recorded and read in
    /// place. When the blend reaches past them, `lay_out` writes the frames one channel is heard
    /// in, starting from the frame it is given.
    #[inline]
    pub(super) fn read(
        &self,
        sample: &SampleData,
        pos: f64,
        step_ratio: f64,
        plain: Range<usize>,
        lay_out: impl Fn(&[f32], isize, &mut Taps),
    ) -> [f64; 2] {
        let base = pos.floor();
        let between = pos - base;
        let first = base as isize - LEAD;
        if first >= plain.start as isize && first + TAPS as isize <= plain.end as isize {
            let right = sample.right.as_deref().unwrap_or(&sample.left);
            if let (Some(left), Some(right)) =
                (in_place(&sample.left, first), in_place(right, first))
            {
                return self.blend(left, right, between, step_ratio);
            }
        }
        self.read_laid_out(sample, first, between, step_ratio, lay_out)
    }

    /// Kept apart so that reading in place never pays for the space the frames are laid out in.
    #[inline(never)]
    fn read_laid_out(
        &self,
        sample: &SampleData,
        first: isize,
        between: f64,
        step_ratio: f64,
        lay_out: impl Fn(&[f32], isize, &mut Taps),
    ) -> [f64; 2] {
        let mut left = [0.0; TAPS];
        lay_out(&sample.left, first, &mut left);
        let Some(channel) = &sample.right else {
            return self.blend(&left, &left, between, step_ratio);
        };
        let mut right = [0.0; TAPS];
        lay_out(channel, first, &mut right);
        self.blend(&left, &right, between, step_ratio)
    }

    #[inline]
    fn blend(&self, left: &Taps, right: &Taps, between: f64, step_ratio: f64) -> [f64; 2] {
        // At the recording's own speed, between no two frames, there is nothing to filter.
        if step_ratio == 1.0 && between == 0.0 {
            return [left, right].map(|taps| f64::from(taps[LEAD as usize]));
        }
        let phase = between * PHASES as f64;
        let row = (phase as usize).min(PHASES - 1);
        let mix = (phase - row as f64) as f32;
        let at = speed_step(step_ratio) * (PHASES + 1) + row;
        weigh([&self.rows[at], &self.rows[at + 1]], mix, [left, right])
            .map(|sums| sanitize_sample_f64(f64::from(sums.iter().sum::<f32>())))
    }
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
fn in_place(channel: &[f32], first: isize) -> Option<&Taps> {
    channel.get(first as usize..)?.first_chunk()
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
        let x = tap as f64 - LEAD as f64 - between;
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
