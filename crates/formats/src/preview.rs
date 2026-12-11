//! Fast metadata inspection for Cadence JSON documents (`.json`, `.preset.json`,
//! `.midi.json`, `filter_grooves.json`) used by File Hub previews.

/// Concise typed summary of an arbitrary JSON file on disk.
#[derive(Clone, Debug, PartialEq)]
pub enum JsonFileSummary {
    Project {
        title: String,
        bars: usize,
        bpm: f64,
        racks: usize,
        nodes: usize,
    },
    MidiProfile {
        name: String,
        mappings: usize,
    },
    FilterGrooveBank {
        grooves: usize,
    },
    RackPreset {
        name: String,
        category: Option<String>,
        zones: usize,
    },
    Unparseable,
    UnknownJson,
}

/// Inspect raw JSON bytes without requiring full project compilation to summarize
/// Cadence projects, presets, MIDI profiles, and filter groove banks.
pub fn peek_json_summary(bytes: &[u8]) -> JsonFileSummary {
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return JsonFileSummary::Unparseable;
    };
    if let Some(proj) = val
        .get("project")
        .or_else(|| val.get("title").map(|_| &val))
    {
        if let (Some(title), Some(bpm), Some(bars)) = (
            proj.get("title").and_then(|v| v.as_str()),
            proj.get("bpm").and_then(|v| v.as_f64()),
            proj.get("bars").and_then(|v| v.as_u64()),
        ) {
            let racks = proj
                .get("racks")
                .and_then(|v| v.as_array())
                .map_or(0, Vec::len);
            let nodes = proj
                .get("nodes")
                .and_then(|v| v.as_array())
                .map_or(0, Vec::len);
            return JsonFileSummary::Project {
                title: title.to_string(),
                bars: bars as usize,
                bpm,
                racks,
                nodes,
            };
        }
    }
    if val.get("mappings").is_some() && val.get("feedback").is_some() {
        let name = val
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Profile")
            .to_string();
        let mappings = val
            .get("mappings")
            .and_then(|v| v.as_array())
            .map_or(0, Vec::len);
        return JsonFileSummary::MidiProfile { name, mappings };
    }
    if let Some(grooves) = val.get("grooves").and_then(|v| v.as_array()) {
        return JsonFileSummary::FilterGrooveBank {
            grooves: grooves.len(),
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
            return JsonFileSummary::RackPreset {
                name: name.to_string(),
                category,
                zones,
            };
        }
    }
    JsonFileSummary::UnknownJson
}
