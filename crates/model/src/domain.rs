//! Validated parse-don't-validate domain primitives for Cadence.
//!
//! Each primitive encodes its canonical domain invariant in private fields and
//! fallible constructors so invalid tempos, velocities, gates, or entity names
//! cannot silently propagate through memory or require scattered defensive checks.

use cadence_dsp::math::{
    sanitize_bpm, sanitize_clamp_f32, step_seconds_at_bpm, DEFAULT_TEMPO_BPM, MAX_TEMPO_BPM,
    MIN_TEMPO_BPM,
};
use cadence_music::event::DEFAULT_GATE;
use cadence_music::event::DEFAULT_VELOCITY;
use cadence_music::event::MAX_GATE_STEPS;
use cadence_music::event::MIN_GATE_STEPS;
use cadence_notation::units::validate_entity_name;
use anyhow::{bail, ensure, Context, Result};
use std::fmt;
use std::ops::Deref;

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
        use cadence_music::tempo::MAX_BARS;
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
