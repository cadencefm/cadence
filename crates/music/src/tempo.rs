//! Tempo and song length as checked values.

use crate::time::MAX_STEPS_PER_BAR;

/// The most bars a song may have.
pub const MAX_BARS: usize = 2048;
/// Largest authored time span, using the widest bar in every position.
pub const MAX_SONG_STEPS: usize = MAX_BARS * MAX_STEPS_PER_BAR;
use anyhow::{ensure, Context, Result};
use cadence_dsp::math::{
    sanitize_bpm, step_seconds_at_bpm, DEFAULT_TEMPO_BPM, MAX_TEMPO_BPM, MIN_TEMPO_BPM,
};
use std::fmt;

/// Positive arrangement horizon, measured in whole bars.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BarCount(usize);

impl BarCount {
    pub fn new(bars: usize) -> Result<Self> {
        ensure!(
            (1..=MAX_BARS).contains(&bars),
            "Arrangement must have 1..={MAX_BARS} bars"
        );
        Ok(Self(bars))
    }

    pub const fn get(self) -> usize {
        self.0
    }
}

impl Default for BarCount {
    fn default() -> Self {
        Self(16)
    }
}

impl fmt::Display for BarCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl TryFrom<usize> for BarCount {
    type Error = anyhow::Error;

    fn try_from(bars: usize) -> Result<Self> {
        Self::new(bars)
    }
}

/// Validated musical tempo in beats per minute (`20.0..=300.0`, strictly finite).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Bpm(f64);

impl Default for Bpm {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Bpm {
    pub const MIN: Self = Self(MIN_TEMPO_BPM);
    pub const MAX: Self = Self(MAX_TEMPO_BPM);
    pub const DEFAULT: Self = Self(DEFAULT_TEMPO_BPM);

    /// Construct a validated tempo, rejecting non-finite or out-of-range values.
    pub fn new(bpm: f64) -> Result<Self> {
        ensure!(
            bpm.is_finite() && (MIN_TEMPO_BPM..=MAX_TEMPO_BPM).contains(&bpm),
            "Tempo must be finite and within {MIN_TEMPO_BPM}..={MAX_TEMPO_BPM} BPM"
        );
        Ok(Self(bpm))
    }

    /// Construct a valid tempo by sanitizing non-finite inputs to [`Self::DEFAULT`] and clamping
    /// into [`MIN_TEMPO_BPM`]`..=`[`MAX_TEMPO_BPM`].
    #[inline]
    pub fn clamped(bpm: f64) -> Self {
        Self(sanitize_bpm(bpm))
    }

    /// Parse a user-entered tempo string (e.g. `"128"`, `"124.5"`, `"136 BPM"`).
    pub fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        ensure!(!trimmed.is_empty(), "Tempo value cannot be empty");
        let lower = trimmed.to_ascii_lowercase();
        let numeric = lower.strip_suffix("bpm").unwrap_or(&lower).trim();
        let value: f64 = numeric
            .parse()
            .with_context(|| format!("Invalid Tempo value '{raw}'"))?;
        Self::new(value)
    }

    #[inline]
    pub const fn as_f64(self) -> f64 {
        self.0
    }

    #[inline]
    pub const fn as_f32(self) -> f32 {
        self.0 as f32
    }

    /// Duration of one 16th-note step in seconds at this tempo.
    #[inline]
    pub fn step_seconds(self) -> f64 {
        step_seconds_at_bpm(self.0)
    }
}

impl TryFrom<f64> for Bpm {
    type Error = anyhow::Error;

    fn try_from(value: f64) -> Result<Self> {
        Self::new(value)
    }
}

impl From<Bpm> for f64 {
    #[inline]
    fn from(bpm: Bpm) -> Self {
        bpm.0
    }
}

impl fmt::Display for Bpm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if (self.0 - self.0.round()).abs() < 0.05 {
            write!(f, "{:.0} BPM", self.0.round())
        } else {
            write!(f, "{:.1} BPM", self.0)
        }
    }
}
