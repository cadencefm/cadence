//! Sound as a device takes it: the one place a level is brought into range on its way to
//! a device.

use cpal::{SizedSample, I24, U24};
use std::num::NonZeroUsize;

/// A level held to full scale: what is past it, however far and with no end, stops at
/// it, and what is not a number is silence.
fn held(level: f32) -> f32 {
    // Every number passes one of the two comparisons; what passes neither is not one.
    if level >= -1.0 {
        level.min(1.0)
    } else if level < -1.0 {
        -1.0
    } else {
        0.0
    }
}

/// The largest a whole number of `bits` holds of either sign, which is full scale, so the
/// two signs reach as far.
const fn full_scale(bits: u32) -> i64 {
    (1 << (bits - 1)) - 1
}

/// Where a whole number of `bits` with no sign has its silence.
const fn silence(bits: u32) -> i64 {
    1 << (bits - 1)
}

/// A level held to full scale as a whole number whose full scale is `full`.
fn whole(level: f32, full: i64) -> i64 {
    (f64::from(level) * full as f64).round() as i64
}

/// A sample as a device takes it.
pub(crate) trait DeviceSample: SizedSample + Send + 'static {
    /// A level already held to full scale, as this kind of sample holds it.
    fn of(level: f32) -> Self;
}

impl DeviceSample for f32 {
    fn of(level: f32) -> Self {
        level
    }
}

impl DeviceSample for i32 {
    fn of(level: f32) -> Self {
        whole(level, const { full_scale(32) }) as i32
    }
}

impl DeviceSample for I24 {
    fn of(level: f32) -> Self {
        // A held level is within the 24 bits.
        I24::new_unchecked(whole(level, const { full_scale(24) }) as i32)
    }
}

impl DeviceSample for i16 {
    fn of(level: f32) -> Self {
        whole(level, const { full_scale(16) }) as i16
    }
}

impl DeviceSample for i8 {
    fn of(level: f32) -> Self {
        whole(level, const { full_scale(8) }) as i8
    }
}

impl DeviceSample for u32 {
    fn of(level: f32) -> Self {
        (whole(level, const { full_scale(32) }) + const { silence(32) }) as u32
    }
}

impl DeviceSample for U24 {
    fn of(level: f32) -> Self {
        // A held level is within the 24 bits.
        U24::new_unchecked((whole(level, const { full_scale(24) }) + const { silence(24) }) as i32)
    }
}

impl DeviceSample for u16 {
    fn of(level: f32) -> Self {
        (whole(level, const { full_scale(16) }) + const { silence(16) }) as u16
    }
}

impl DeviceSample for u8 {
    fn of(level: f32) -> Self {
        (whole(level, const { full_scale(8) }) + const { silence(8) }) as u8
    }
}

/// Writes stereo frames into a device's buffer of `channels` channels to a frame, one of
/// `frames` for each frame the buffer holds whole, each level held to full scale here and
/// nowhere else. A device of one channel is given the two at half each; one of more is
/// given them on its first two and silence on the rest. What is left of the buffer past
/// its last whole frame is silence.
pub(crate) fn deliver<S: DeviceSample>(frames: &[[f32; 2]], out: &mut [S], channels: NonZeroUsize) {
    let mut device = out.chunks_exact_mut(channels.get());
    for (frame, &[left, right]) in (&mut device).zip(frames) {
        if let [only] = frame {
            *only = S::of(held(0.5 * left + 0.5 * right));
        } else if let [first, second, rest @ ..] = frame {
            *first = S::of(held(left));
            *second = S::of(held(right));
            rest.fill(S::EQUILIBRIUM);
        }
    }
    device.into_remainder().fill(S::EQUILIBRIUM);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channels(count: usize) -> NonZeroUsize {
        NonZeroUsize::new(count).unwrap()
    }

    fn delivered<S: DeviceSample>(frames: &[[f32; 2]], channels: usize) -> Vec<S> {
        let mut out = vec![S::EQUILIBRIUM; frames.len() * channels];
        deliver(frames, &mut out, self::channels(channels));
        out
    }

    #[test]
    fn a_level_is_held_to_full_scale_and_what_is_no_number_is_silence() {
        let frames = [
            [0.25, -0.5],
            [1.5, -2.0],
            [f32::INFINITY, f32::NEG_INFINITY],
            [f32::NAN, 1.0],
        ];
        let out: Vec<f32> = delivered(&frames, 2);
        assert_eq!(out, [0.25, -0.5, 1.0, -1.0, 1.0, -1.0, 0.0, 1.0]);
    }

    #[test]
    fn a_device_of_more_channels_hears_the_two_on_its_first_and_silence_on_the_rest() {
        let frames = [[0.5, -0.25], [1.0, 0.0]];
        let out: Vec<f32> = delivered(&frames, 4);
        assert_eq!(out, [0.5, -0.25, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
        // Silence in a format with no sign is the middle of its range.
        let out: Vec<u16> = delivered(&frames, 3);
        assert_eq!(out, [49_152, 24_576, 32_768, 65_535, 32_768, 32_768]);
    }

    #[test]
    fn a_device_of_one_channel_hears_the_two_at_half_each_held_once_summed() {
        let frames = [[0.5, 0.25], [1.0, 1.0], [2.0, 2.0], [-1.0, 1.0]];
        let out: Vec<f32> = delivered(&frames, 1);
        assert_eq!(out, [0.375, 1.0, 1.0, 0.0]);
    }

    #[test]
    fn whole_numbers_reach_the_largest_their_bits_hold_of_either_sign() {
        let frames = [[1.0, -1.0], [0.5, 0.0]];
        let out: Vec<i16> = delivered(&frames, 2);
        // Half of 32,767 is 16,383.5, which rounds away from nothing.
        assert_eq!(out, [32_767, -32_767, 16_384, 0]);
        let out: Vec<i32> = delivered(&frames, 2);
        assert_eq!(out, [2_147_483_647, -2_147_483_647, 1_073_741_824, 0]);
        let out: Vec<I24> = delivered(&frames, 2);
        let out: Vec<i32> = out.into_iter().map(I24::inner).collect();
        assert_eq!(out, [8_388_607, -8_388_607, 4_194_304, 0]);
        let out: Vec<i8> = delivered(&frames, 2);
        assert_eq!(out, [127, -127, 64, 0]);
        let out: Vec<u8> = delivered(&frames, 2);
        assert_eq!(out, [255, 1, 192, 128]);
        let out: Vec<u32> = delivered(&frames, 2);
        assert_eq!(out, [4_294_967_295, 1, 3_221_225_472, 2_147_483_648]);
        let out: Vec<U24> = delivered(&frames, 2);
        let out: Vec<i32> = out.into_iter().map(U24::inner).collect();
        assert_eq!(out, [16_777_215, 1, 12_582_912, 8_388_608]);
    }

    #[test]
    fn what_is_past_the_last_whole_frame_is_silence() {
        let mut out = [9_i16; 5];
        deliver(&[[0.5, 0.5], [0.5, 0.5]], &mut out, channels(2));
        assert_eq!(out, [16_384, 16_384, 16_384, 16_384, 0]);
    }
}
