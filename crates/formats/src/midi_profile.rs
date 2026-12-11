//! On-disk JSON persistence for [`MidiProfile`] (`.midi.json`).

use crate::dto::config::MidiProfileDto;
use anyhow::{Context, Result};
use cadence_core::midi_map::{MidiProfile, MAX_MIDI_PROFILE_BYTES};
use cadence_core::store::{read_bounded, write_atomic};
use std::path::Path;

/// Validate and serialize a [`MidiProfile`] to pretty JSON bytes with a trailing newline.
pub fn write_midi_profile_json(profile: &MidiProfile) -> Result<Vec<u8>> {
    profile.validate()?;
    let dto = MidiProfileDto::from(profile);
    let mut bytes = serde_json::to_vec_pretty(&dto).context("Serializing MidiProfile")?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Parse and validate a [`MidiProfile`] from JSON bytes.
pub fn parse_midi_profile_json(bytes: &[u8]) -> Result<MidiProfile> {
    let dto: MidiProfileDto = serde_json::from_slice(bytes).context("Parsing MIDI profile JSON")?;
    let profile = MidiProfile::from(dto);
    profile.validate()?;
    Ok(profile)
}

/// Validate and atomically save a [`MidiProfile`] to disk.
pub fn save_midi_profile(path: &Path, profile: &MidiProfile) -> Result<()> {
    let bytes = write_midi_profile_json(profile)?;
    write_atomic(path, MAX_MIDI_PROFILE_BYTES, |buf| {
        buf.extend_from_slice(&bytes);
        Ok(())
    })
}

/// Read, parse, and validate a [`MidiProfile`] from disk with bounded size limits.
pub fn load_midi_profile(path: &Path) -> Result<MidiProfile> {
    let bytes = read_bounded(path, MAX_MIDI_PROFILE_BYTES)
        .with_context(|| format!("Reading MIDI profile {}", path.display()))?;
    parse_midi_profile_json(&bytes)
}
