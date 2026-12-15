//! Sound as a device takes it: the one place a level is brought into range on its way to
//! a device, using the one quantization rule in [`cadence_dsp::level::quantize_pcm`].

use cadence_dsp::finite::sanitize_clamp;
use cadence_dsp::level::{quantize_pcm, PcmBits};
use cpal::{SizedSample, I24, U24};
use std::num::NonZeroUsize;

/// Where an unsigned whole number of `bits` has its silence: `2^(bits - 1)`.
const fn midpoint(bits: u32) -> i64 {
    1_i64 << (bits - 1)
}

/// A sample as a device takes it.
pub(crate) trait DeviceSample: SizedSample + Send + 'static {
    /// Brings `level` into full scale (non-numbers as silence) and encodes it for the
    /// device.
    fn of(level: f32) -> Self;
}

impl DeviceSample for f32 {
    fn of(level: f32) -> Self {
        sanitize_clamp(level, -1.0, 1.0, 0.0)
    }
}

impl DeviceSample for i32 {
    fn of(level: f32) -> Self {
        quantize_pcm(level, PcmBits::B32)
    }
}

impl DeviceSample for I24 {
    fn of(level: f32) -> Self {
        // `quantize_pcm` at 24 bits is within `-8_388_607..=8_388_607`.
        I24::new_unchecked(quantize_pcm(level, PcmBits::B24))
    }
}

impl DeviceSample for i16 {
    fn of(level: f32) -> Self {
        quantize_pcm(level, PcmBits::B16) as i16
    }
}

impl DeviceSample for i8 {
    fn of(level: f32) -> Self {
        quantize_pcm(level, PcmBits::B8) as i8
    }
}

impl DeviceSample for u32 {
    fn of(level: f32) -> Self {
        (i64::from(quantize_pcm(level, PcmBits::B32)) + const { midpoint(32) }) as u32
    }
}

impl DeviceSample for U24 {
    fn of(level: f32) -> Self {
        // `quantize_pcm` at 24 bits plus `2^23` is within `1..=16_777_215`.
        U24::new_unchecked(quantize_pcm(level, PcmBits::B24) + const { midpoint(24) as i32 })
    }
}

impl DeviceSample for u16 {
    fn of(level: f32) -> Self {
        (i32::from(quantize_pcm(level, PcmBits::B16) as i16) + const { midpoint(16) as i32 }) as u16
    }
}

impl DeviceSample for u8 {
    fn of(level: f32) -> Self {
        (quantize_pcm(level, PcmBits::B8) + const { midpoint(8) as i32 }) as u8
    }
}

/// Writes stereo frames into a device's buffer of `channels` channels to a frame, one of
/// `frames` for each frame the buffer holds whole, each level held to full scale here and
/// nowhere else. A device of one channel is given the two at half each, folded before
/// clamping; one of more is given them on its first two and silence on the rest. What is
/// left of the buffer past its last whole frame is silence.
pub(crate) fn deliver<S: DeviceSample>(frames: &[[f32; 2]], out: &mut [S], channels: NonZeroUsize) {
    let mut device = out.chunks_exact_mut(channels.get());
    for (frame, &[left, right]) in (&mut device).zip(frames) {
        if let [only] = frame {
            *only = S::of(0.5 * left + 0.5 * right);
        } else if let [first, second, rest @ ..] = frame {
            *first = S::of(left);
            *second = S::of(right);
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
    fn a_device_of_one_channel_hears_the_two_at_half_each_folded_then_held() {
        // `[2.0, -1.0]` folds to `0.5 * 2.0 + 0.5 * (-1.0) = 0.5`; holding before summing
        // would give `0.0`.
        let frames = [
            [0.5, 0.25],
            [1.0, 1.0],
            [2.0, 2.0],
            [-1.0, 1.0],
            [2.0, -1.0],
        ];
        let out: Vec<f32> = delivered(&frames, 1);
        assert_eq!(out, [0.375, 1.0, 1.0, 0.0, 0.5]);
        let out: Vec<i16> = delivered(&[[2.0, -1.0]], 1);
        assert_eq!(out, [16_384]);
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
    fn stream_delivery_matches_the_exhaustive_16_bit_level_table() {
        let table = cadence_testkit::pcm_i16_levels();
        let frames: Vec<[f32; 2]> = table.iter().map(|&(level, _)| [level, level]).collect();
        let signed: Vec<i16> = delivered(&frames, 2);
        let unsigned: Vec<u16> = delivered(&frames, 2);
        for (index, &(level, expected)) in table.iter().enumerate() {
            assert_eq!(
                signed[2 * index],
                expected,
                "signed index {index} level={level:?} (0x{:08x})",
                level.to_bits()
            );
            assert_eq!(signed[2 * index + 1], expected);
            let expected_u16 = (i32::from(expected) + 32_768) as u16;
            assert_eq!(
                unsigned[2 * index],
                expected_u16,
                "unsigned index {index} level={level:?} (0x{:08x})",
                level.to_bits()
            );
        }
    }

    #[test]
    fn what_is_past_the_last_whole_frame_is_silence() {
        let mut out = [9_i16; 5];
        deliver(&[[0.5, 0.5], [0.5, 0.5]], &mut out, channels(2));
        assert_eq!(out, [16_384, 16_384, 16_384, 16_384, 0]);
    }
}
