//! Level as decibels, amplitude, and signed PCM whole numbers.

use crate::finite::sanitize_clamp;
use crate::float::Float;

/// What [`lin_to_db`] answers for silence.
pub const DB_FLOOR: f64 = -120.0;
/// The amplitude at [`DB_FLOOR`]. At or below it, a level is silence.
pub const LIN_FLOOR: f64 = 1e-6;
/// The most decibels [`db_to_lin`] raises ten to, so its answer is always a number.
const DB_CEILING: f64 = 300.0;

/// Signed PCM bit widths supported by [`quantize_pcm`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum PcmBits {
    /// 8-bit signed PCM (`-127..=127`).
    B8 = 8,
    /// 16-bit signed PCM (`-32_767..=32_767`).
    B16 = 16,
    /// 24-bit signed PCM (`-8_388_607..=8_388_607`).
    B24 = 24,
    /// 32-bit signed PCM (`-2_147_483_647..=2_147_483_647`).
    B32 = 32,
}

impl PcmBits {
    /// Largest magnitude held of either sign: `2^(bits - 1) - 1`.
    #[inline]
    pub const fn full_scale(self) -> i32 {
        ((1_u32 << (self as u32 - 1)) - 1) as i32
    }
}

/// Quantizes a level to a signed whole number of `bits` (`8`, `16`, `24` or `32`):
/// brought into `[-1.0, 1.0]` with [`sanitize_clamp`] (non-numbers as silence), scaled by
/// `2^(bits - 1) - 1`, and rounded half away from zero.
///
/// Computed in exact integer arithmetic on the IEEE-754 representation so every `f32`
/// level rounds identically to infinite-precision arithmetic at all four widths,
/// including 32 bits where `f64` cannot hold the 55-bit product exactly.
#[inline]
pub fn quantize_pcm(level: f32, bits: PcmBits) -> i32 {
    let clamped = sanitize_clamp(level, -1.0, 1.0, 0.0);
    let full = bits.full_scale();
    let raw = clamped.to_bits();
    let neg = (raw >> 31) != 0;
    let mag = raw & 0x7FFF_FFFF;
    if mag >= 0x3F80_0000 {
        return if neg { -full } else { full };
    }
    let exp = mag >> 23;
    // Subnormals (`exp == 0`) and normals with `|x| < 2^-32` (`exp <= 94`, shift >= 56)
    // satisfy `|x| * (2^31 - 1) < 0.5`, so they always round to zero.
    if exp <= 94 {
        return 0;
    }
    let mant = u64::from((1_u32 << 23) | (mag & 0x7F_FFFF));
    let shift = 150 - exp;
    let rounded = ((mant * full as u64) + (1_u64 << (shift - 1))) >> shift;
    let signed = rounded as i32;
    if neg {
        -signed
    } else {
        signed
    }
}

/// Decibels as amplitude: `10^(db / 20)`. What is not a number is silence.
#[inline]
pub fn db_to_lin<F: Float>(db: F) -> F {
    if !db.is_finite() || db <= F::of(-DB_CEILING) {
        return F::ZERO;
    }
    F::of(10.0).powf(db.min(F::of(DB_CEILING)) / F::of(20.0))
}

/// Amplitude as decibels, no lower than [`DB_FLOOR`].
#[inline]
pub fn lin_to_db<F: Float>(lin: F) -> F {
    if !lin.is_finite() || lin <= F::of(LIN_FLOOR) {
        return F::of(DB_FLOOR);
    }
    (F::of(20.0) * lin.log10()).max(F::of(DB_FLOOR))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Independent exact rational oracle for `round_half_away_from_zero(clamp(x, -1, 1) * (2^(bits-1)-1))`.
    fn exact_pcm(level: f32, bits: u32) -> i32 {
        if level.is_nan() {
            return 0;
        }
        let full = (1_i128 << (bits - 1)) - 1;
        if level >= 1.0 {
            return full as i32;
        }
        if level <= -1.0 {
            return -full as i32;
        }
        let raw = level.to_bits();
        let neg = (raw >> 31) != 0;
        let exp = (raw >> 23) & 0xFF;
        let frac = raw & 0x7F_FFFF;
        if exp == 0 && frac == 0 {
            return 0;
        }
        let (mant, shift): (u128, u32) = if exp == 0 {
            // Subnormal: frac * 2^-149
            (u128::from(frac), 149)
        } else {
            // Normal: (2^23 + frac) * 2^(exp - 150)
            (u128::from((1_u32 << 23) | frac), 150 - exp)
        };
        if shift >= 127 {
            return 0;
        }
        let num = mant * (full as u128);
        let half = 1_u128 << (shift - 1);
        let mag = ((num + half) >> shift) as i32;
        if neg {
            -mag
        } else {
            mag
        }
    }

    #[test]
    fn a_level_goes_to_amplitude_and_back() {
        for db in [-96.0_f32, -24.0, -6.0, 0.0, 6.0, 18.0] {
            assert!((lin_to_db(db_to_lin(db)) - db).abs() < 1e-4, "db={db}");
            let wide = f64::from(db);
            assert!((lin_to_db(db_to_lin(wide)) - wide).abs() < 1e-9);
        }
        assert!((db_to_lin(0.0_f32) - 1.0).abs() < 1e-7);
        assert!((db_to_lin(-6.0206_f32) - 0.5).abs() < 1e-4);
    }

    #[test]
    fn silence_reads_as_the_floor_and_no_level_is_past_counting() {
        assert_eq!(lin_to_db(0.0_f32), DB_FLOOR as f32);
        assert_eq!(lin_to_db(-1.0_f32), DB_FLOOR as f32);
        assert_eq!(lin_to_db(f32::NAN), DB_FLOOR as f32);
        assert_eq!(lin_to_db(0.0_f64), DB_FLOOR);
        assert_eq!(db_to_lin(f32::NAN), 0.0);
        assert_eq!(db_to_lin(f32::INFINITY), 0.0);
        assert!(db_to_lin(10_000.0_f32).is_finite());
        assert_eq!(db_to_lin(10_000.0_f32), db_to_lin(DB_CEILING as f32));
        assert_eq!(db_to_lin(10_000.0_f64), db_to_lin(DB_CEILING));
    }

    #[test]
    fn quantize_pcm_matches_exact_arithmetic_at_every_width_and_special_value() {
        let specials = [
            0.0_f32,
            -0.0,
            1.0,
            -1.0,
            1.0_f32.next_down(),
            (-1.0_f32).next_up(),
            1.0_f32.next_up(),
            (-1.0_f32).next_down(),
            0.5,
            -0.5,
            0.5_f32.next_down(),
            0.5_f32.next_up(),
            (-0.5_f32).next_down(),
            (-0.5_f32).next_up(),
            f32::MIN_POSITIVE,
            -f32::MIN_POSITIVE,
            f32::from_bits(1),
            -f32::from_bits(1),
            f32::from_bits(0x007F_FFFF),
            -f32::from_bits(0x007F_FFFF),
            2.0_f32.powi(-32),
            2.0_f32.powi(-32).next_up(),
            -2.0_f32.powi(-32),
            -2.0_f32.powi(-32).next_up(),
            1.525_925_5e-5,
            -1.525_925_5e-5,
            2.5,
            -3.0,
            f32::MAX,
            -f32::MAX,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ];
        for bits in [PcmBits::B8, PcmBits::B16, PcmBits::B24, PcmBits::B32] {
            for level in specials {
                assert_eq!(
                    quantize_pcm(level, bits),
                    exact_pcm(level, bits as u32),
                    "bits={} level={level:?} (0x{:08x})",
                    bits as u32,
                    level.to_bits()
                );
            }
        }
        // Half-way points round away from zero at every width.
        assert_eq!(quantize_pcm(0.5, PcmBits::B8), 64);
        assert_eq!(quantize_pcm(-0.5, PcmBits::B8), -64);
        assert_eq!(quantize_pcm(0.5, PcmBits::B16), 16_384);
        assert_eq!(quantize_pcm(-0.5, PcmBits::B16), -16_384);
        assert_eq!(quantize_pcm(0.5, PcmBits::B24), 4_194_304);
        assert_eq!(quantize_pcm(-0.5, PcmBits::B24), -4_194_304);
        assert_eq!(quantize_pcm(0.5, PcmBits::B32), 1_073_741_824);
        assert_eq!(quantize_pcm(-0.5, PcmBits::B32), -1_073_741_824);
    }

    #[test]
    fn quantize_pcm_is_exact_at_32_bits_where_f64_double_rounds() {
        // At 32 bits, `mant * (2^31 - 1)` needs 55 bits, exceeding f64's 53-bit significand.
        // These four f32 values sit just below half-integers, so f64 double-rounds them up
        // while exact integer arithmetic rounds them down in magnitude.
        let cases = [
            (f32::from_bits(0x3f00_0001), 1_073_741_951_i32),
            (f32::from_bits(0x3f00_0002), 1_073_742_079_i32),
            (-f32::from_bits(0x3f00_0001), -1_073_741_951_i32),
            (-f32::from_bits(0x3f00_0002), -1_073_742_079_i32),
        ];
        for (level, expected) in cases {
            assert_eq!(exact_pcm(level, 32), expected);
            assert_eq!(quantize_pcm(level, PcmBits::B32), expected);
            let via_f64 = (f64::from(level) * f64::from(i32::MAX)).round() as i32;
            assert_ne!(
                via_f64,
                expected,
                "expected f64 to differ at 0x{:08x}",
                level.to_bits()
            );
        }
    }

    #[test]
    fn quantize_pcm_matches_every_8_bit_and_16_bit_rounding_boundary() {
        for (bits, full) in [(PcmBits::B8, 127_i32), (PcmBits::B16, 32_767_i32)] {
            for step in -full..full {
                let boundary = ((2 * step + 1) as f64 / (2.0 * f64::from(full))) as f32;
                for level in [boundary.next_down(), boundary, boundary.next_up()] {
                    assert_eq!(
                        quantize_pcm(level, bits),
                        exact_pcm(level, bits as u32),
                        "bits={} step={step} level={level:?} (0x{:08x})",
                        bits as u32,
                        level.to_bits()
                    );
                }
            }
        }
    }
}
