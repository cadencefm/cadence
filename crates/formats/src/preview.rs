//! Fast metadata inspection for Cadence JSON documents (`.json`, `.preset.json`,
//! `.midi.json`, `filter_grooves.json`) used by File Hub previews.

use crate::{dto::config::MidiProfileDto, project::ProjectIdentity};
use cadence_core::store::FileMetadataSummary;
use serde::{de::IgnoredAny, Deserialize};

#[derive(Deserialize)]
struct ProjectSummary {
    title: String,
    bpm: f64,
    bars: usize,
    racks: Vec<IgnoredAny>,
    nodes: Vec<IgnoredAny>,
}

fn project_summary(project: &serde_json::Value) -> FileMetadataSummary {
    let Ok(identity) = ProjectIdentity::deserialize(project) else {
        return FileMetadataSummary::Unparseable;
    };
    if let Err(err) = identity.check() {
        return FileMetadataSummary::UnsupportedProject {
            reason: err.to_string(),
        };
    }
    let Ok(summary) = ProjectSummary::deserialize(project) else {
        return FileMetadataSummary::Unparseable;
    };
    FileMetadataSummary::Project {
        title: summary.title,
        bars: summary.bars,
        bpm: summary.bpm,
        racks: summary.racks.len(),
        nodes: summary.nodes.len(),
    }
}

/// Inspect raw JSON bytes without requiring full project compilation to summarize
/// Cadence projects, presets, MIDI profiles, and filter groove banks.
pub fn peek_json_summary(bytes: &[u8]) -> FileMetadataSummary {
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return FileMetadataSummary::Unparseable;
    };
    if val.get("title").is_some() && (val.get("version").is_some() || val.get("bars").is_some()) {
        return project_summary(&val);
    }
    // Mappings and feedback are optional. Let the profile codec distinguish
    // a minimal controller from other resources with an id and name.
    if val.get("id").is_some() {
        if let Ok(profile) = MidiProfileDto::deserialize(&val) {
            return FileMetadataSummary::MidiProfile {
                name: profile.name,
                mappings: profile.mappings.len(),
            };
        }
    }
    if let Some(grooves) = val.get("grooves") {
        return match grooves.as_array() {
            Some(rows) => FileMetadataSummary::FilterGrooveBank {
                grooves: rows.len(),
            },
            None => FileMetadataSummary::Unparseable,
        };
    }
    if let Some(patch) = val.get("patch") {
        if let Some(name) = val.get("name").and_then(|v| v.as_str()) {
            let category = val
                .get("category")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let zones = patch
                .get("zones")
                .and_then(|v| v.as_array())
                .map_or(0, Vec::len);
            return FileMetadataSummary::RackPreset {
                name: name.to_string(),
                category,
                zones,
            };
        }
    }
    FileMetadataSummary::Unknown
}
