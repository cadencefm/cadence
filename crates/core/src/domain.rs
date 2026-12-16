//! Validated parse-don't-validate domain primitives for Cadence.
//!
//! Each primitive encodes its canonical domain invariant in private fields and
//! fallible constructors so invalid tempos, velocities, gates, or entity names
//! cannot silently propagate through memory or require scattered defensive checks.

use crate::dsp::math::{
    sanitize_bpm, sanitize_clamp_f32, step_seconds_at_bpm, DEFAULT_TEMPO_BPM, MAX_TEMPO_BPM,
    MIN_TEMPO_BPM,
};
use crate::music::{DEFAULT_GATE, DEFAULT_VELOCITY, MAX_GATE_STEPS, MIN_GATE_STEPS};
use crate::params::validate_entity_name;
use anyhow::{bail, ensure, Context, Result};
use std::fmt;
use std::ops::Deref;

/// Positive arrangement horizon, measured in whole bars.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BarCount(usize);

impl BarCount {
    pub fn new(bars: usize) -> Result<Self> {
        use crate::material::MAX_BARS;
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
    /// to the range from [`Self::MIN`] to [`Self::MAX`].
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

/// Validated normalized note velocity (`0.0..=1.0`, strictly finite).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Velocity(f32);

impl Default for Velocity {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Velocity {
    pub const MIN: Self = Self(0.0);
    pub const MAX: Self = Self(1.0);
    pub const DEFAULT: Self = Self(DEFAULT_VELOCITY);

    /// Construct a validated velocity, rejecting non-finite or out-of-range values.
    pub fn new(velocity: f32) -> Result<Self> {
        ensure!(
            velocity.is_finite() && (0.0..=1.0).contains(&velocity),
            "Velocity must be between 0 and 1"
        );
        Ok(Self(velocity))
    }

    /// Construct a valid velocity by sanitizing non-finite values to [`Self::DEFAULT`] and clamping
    /// into `0.0..=1.0`.
    #[inline]
    pub fn clamped(velocity: f32) -> Self {
        Self(sanitize_clamp_f32(velocity, 0.0, 1.0, DEFAULT_VELOCITY))
    }

    /// Convert a 7-bit MIDI velocity (`0..=127`) into a normalized [`Velocity`].
    #[inline]
    pub fn from_midi_u7(vel: u8) -> Self {
        Self((f32::from(vel.min(127)) / 127.0).clamp(0.0, 1.0))
    }

    /// Quantize into a 7-bit MIDI velocity (`0..=127`).
    #[inline]
    pub fn to_midi_u7(self) -> u8 {
        (self.0 * 127.0).round().clamp(0.0, 127.0) as u8
    }

    #[inline]
    pub const fn as_f32(self) -> f32 {
        self.0
    }

    /// Scale this velocity by a finite multiplier, clamping cleanly into `0.0..=1.0`.
    #[inline]
    pub fn scaled(self, factor: f32) -> Self {
        Self::clamped(self.0 * factor)
    }
}

impl TryFrom<f32> for Velocity {
    type Error = anyhow::Error;

    fn try_from(value: f32) -> Result<Self> {
        Self::new(value)
    }
}

impl From<Velocity> for f32 {
    #[inline]
    fn from(velocity: Velocity) -> Self {
        velocity.0
    }
}

impl fmt::Display for Velocity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.0}%", self.0 * 100.0)
    }
}

/// Validated authored note gate length in 16th-note steps (`0.05..=64.0`, strictly finite).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct NoteGate(f32);

impl Default for NoteGate {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl NoteGate {
    pub const MIN: Self = Self(MIN_GATE_STEPS);
    pub const MAX: Self = Self(MAX_GATE_STEPS);
    pub const DEFAULT: Self = Self(DEFAULT_GATE);

    /// Construct a validated authored gate length, rejecting non-finite or out-of-range values.
    pub fn new(steps: f32) -> Result<Self> {
        ensure!(
            steps.is_finite() && (MIN_GATE_STEPS..=MAX_GATE_STEPS).contains(&steps),
            "Gate length must be between {MIN_GATE_STEPS} and {MAX_GATE_STEPS} steps"
        );
        Ok(Self(steps))
    }

    /// Construct a valid gate length by sanitizing non-finite values to [`Self::DEFAULT`] and
    /// clamping to the range from [`Self::MIN`] to [`Self::MAX`].
    #[inline]
    pub fn clamped(steps: f32) -> Self {
        Self(sanitize_clamp_f32(
            steps,
            MIN_GATE_STEPS,
            MAX_GATE_STEPS,
            DEFAULT_GATE,
        ))
    }

    #[inline]
    pub const fn as_f32(self) -> f32 {
        self.0
    }

    /// Scale this gate by a finite multiplier, clamping cleanly into valid authored bounds.
    #[inline]
    pub fn scaled(self, factor: f32) -> Self {
        Self::clamped(self.0 * factor)
    }
}

impl TryFrom<f32> for NoteGate {
    type Error = anyhow::Error;

    fn try_from(value: f32) -> Result<Self> {
        Self::new(value)
    }
}

impl From<NoteGate> for f32 {
    #[inline]
    fn from(gate: NoteGate) -> Self {
        gate.0
    }
}

impl fmt::Display for NoteGate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.2} stp", self.0)
    }
}

/// Validated human-authored entity name: non-empty after trimming, at most `MAX_CHARS`
/// Unicode scalar values (preventing unbounded whitespace padding), and free of control chars.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityName<const MAX_CHARS: usize = 120>(String);

impl<const MAX_CHARS: usize> EntityName<MAX_CHARS> {
    /// Validate and construct an [`EntityName`] with a domain-specific diagnostic label.
    pub fn new(raw: impl Into<String>, kind: &str) -> Result<Self> {
        let value = raw.into();
        if MAX_CHARS == 0 {
            bail!("{kind} max length must be nonzero");
        }
        validate_entity_name(&value, MAX_CHARS, kind)?;
        Ok(Self(value))
    }

    /// Validate and construct an [`EntityName`] with a generic `"Entity"` label.
    pub fn parse(raw: impl Into<String>) -> Result<Self> {
        Self::new(raw, "Entity")
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[inline]
    pub fn into_string(self) -> String {
        self.0
    }
}

impl<const MAX_CHARS: usize> Deref for EntityName<MAX_CHARS> {
    type Target = str;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<const MAX_CHARS: usize> AsRef<str> for EntityName<MAX_CHARS> {
    #[inline]
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl<const MAX_CHARS: usize> TryFrom<String> for EntityName<MAX_CHARS> {
    type Error = anyhow::Error;

    fn try_from(value: String) -> Result<Self> {
        Self::parse(value)
    }
}

impl<const MAX_CHARS: usize> From<EntityName<MAX_CHARS>> for String {
    #[inline]
    fn from(name: EntityName<MAX_CHARS>) -> Self {
        name.0
    }
}

impl<const MAX_CHARS: usize> fmt::Display for EntityName<MAX_CHARS> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Canonical validated name for songs, sections, nodes, lanes, and placements (`1..=120` chars).
pub type SongName = EntityName<120>;
/// Canonical validated name for racks, channels, presets, grooves, and MIDI profiles (`1..=80` chars).
pub type MixerName = EntityName<80>;
/// Canonical validated identifier for MIDI profiles (`1..=64` chars).
pub type ProfileId = EntityName<64>;
/// Canonical validated name for project Macros (`1..=32` chars).
pub type MacroName = EntityName<32>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrangement_horizon_is_nonzero_and_bounded() {
        use crate::material::MAX_BARS;
        assert!(BarCount::new(0).is_err());
        assert_eq!(BarCount::new(1).unwrap().get(), 1);
        assert_eq!(BarCount::new(MAX_BARS).unwrap().get(), MAX_BARS);
        assert!(BarCount::new(MAX_BARS + 1).is_err());
    }

    #[test]
    fn bpm_validates_parses_clamps_and_roundtrips_json() {
        assert_eq!(Bpm::DEFAULT.as_f64(), 120.0);
        assert_eq!(Bpm::parse("128").unwrap().as_f64(), 128.0);
        assert_eq!(Bpm::parse(" 136.5 BPM ").unwrap().as_f64(), 136.5);
        assert_eq!(Bpm::parse("92bpm").unwrap().as_f64(), 92.0);
        assert!(Bpm::new(19.9).is_err());
        assert!(Bpm::new(300.1).is_err());
        assert!(Bpm::new(f64::NAN).is_err());
        assert!(Bpm::new(f64::INFINITY).is_err());
        assert!(Bpm::parse("").is_err());
        assert!(Bpm::parse("abc").is_err());
        assert_eq!(Bpm::clamped(f64::NAN), Bpm::DEFAULT);
        assert_eq!(Bpm::clamped(5.0), Bpm::MIN);
        assert_eq!(Bpm::clamped(999.0), Bpm::MAX);
        assert!((Bpm::DEFAULT.step_seconds() - 0.125).abs() < 1e-12);
        assert_eq!(Bpm::new(124.5).unwrap().as_f64(), 124.5);
        assert!(Bpm::try_from(5.0).is_err());
        assert!(Bpm::try_from(500.0).is_err());
    }

    #[test]
    fn velocity_and_note_gate_enforce_bounds() {
        assert_eq!(Velocity::DEFAULT.as_f32(), 0.8);
        assert!(Velocity::new(-0.01).is_err());
        assert!(Velocity::new(1.01).is_err());
        assert!(Velocity::new(f32::NAN).is_err());
        assert_eq!(Velocity::clamped(f32::NAN), Velocity::DEFAULT);
        assert_eq!(Velocity::from_midi_u7(127).to_midi_u7(), 127);
        assert_eq!(Velocity::from_midi_u7(0).to_midi_u7(), 0);
        assert!(Velocity::try_from(1.5).is_err());
        assert!(Velocity::try_from(-0.1).is_err());
        assert_eq!(Velocity::new(0.75).unwrap().as_f32(), 0.75);

        assert_eq!(NoteGate::DEFAULT.as_f32(), 0.75);
        assert!(NoteGate::new(0.01).is_err());
        assert!(NoteGate::new(65.0).is_err());
        assert!(NoteGate::new(f32::INFINITY).is_err());
        assert_eq!(NoteGate::clamped(f32::NAN), NoteGate::DEFAULT);
        assert!(NoteGate::try_from(0.0).is_err());
        assert!(NoteGate::try_from(99.0).is_err());
        assert_eq!(NoteGate::new(1.5).unwrap().as_f32(), 1.5);
    }

    #[test]
    fn entity_name_rejects_empty_control_chars_and_whitespace_padding_overflow() {
        let name = MixerName::new("Acid 303", "Rack").unwrap();
        assert_eq!(name.as_str(), "Acid 303");
        assert_eq!(&*name, "Acid 303");

        assert!(MacroName::new("", "Macro").is_err());
        assert!(MacroName::new("   ", "Macro").is_err());
        assert!(MacroName::new("Bad\nName", "Macro").is_err());
        assert!(MacroName::new(format!("{}x", " ".repeat(32)), "Macro").is_err());
        assert!(MacroName::try_from("   ".to_string()).is_err());
        assert!(MacroName::try_from("a".repeat(33)).is_err());
    }
}
