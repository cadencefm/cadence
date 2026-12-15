//! Level as decibels and as amplitude.

use crate::float::Float;

/// What [`lin_to_db`] answers for silence.
pub const DB_FLOOR: f64 = -120.0;
/// The amplitude at [`DB_FLOOR`]. At or below it, a level is silence.
pub const LIN_FLOOR: f64 = 1e-6;
/// The most decibels [`db_to_lin`] raises ten to, so its answer is always a number.
const DB_CEILING: f64 = 300.0;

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
}
