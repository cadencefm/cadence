//! On-disk JSON persistence and discovery for [`MidiProfile`] (`.midi.json`).

use crate::dto::config::MidiProfileDto;
use anyhow::{Context, Result};
use cadence_core::midi_map::{
    MidiProfile, MidiProfileCatalog, MidiProfileWarning, MAX_MIDI_PROFILE_BYTES,
};
use cadence_core::store::{read_bounded, write_atomic, BoundedFileWalker};
use std::collections::HashMap;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

/// Files and folders looked at under each folder, so that a stray link cannot stall the editor.
const MAX_SCAN_ITEMS: usize = 1024;

/// Validate and serialize a [`MidiProfile`] to pretty JSON bytes with a trailing newline.
pub fn write_midi_profile_json(profile: &MidiProfile) -> Result<Vec<u8>> {
    profile.validate()?;
    let dto = MidiProfileDto::from(profile);
    let mut bytes = serde_json::to_vec_pretty(&dto).context("Serializing MidiProfile")?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Parse and validate the [`MidiProfile`] that the file at `path` holds in `bytes`.
pub fn parse_midi_profile_json(path: &Path, bytes: &[u8]) -> Result<MidiProfile> {
    let dto: MidiProfileDto = serde_json::from_slice(bytes).context("Parsing MIDI profile JSON")?;
    let profile = dto.into_profile(MidiProfile::id_for_file(path));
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
    parse_midi_profile_json(path, &bytes)
}

/// Read the profiles in the musician's `controllers` folder, beside their configuration, and
/// then those that ship with Cadence.
pub fn discover_midi_profiles() -> MidiProfileCatalog {
    let roots = [
        crate::config::default_config_dir(),
        crate::resources::bundled_root(),
    ];
    let folders: Vec<_> = roots
        .into_iter()
        .flatten()
        .map(|root| root.join("controllers"))
        .collect();
    discover_midi_profiles_in(&folders)
}

/// Read every `.midi.json` file under `folders`. Where two folders hold a file with the same
/// name, the earlier folder's is used. A missing folder holds none.
pub fn discover_midi_profiles_in(folders: &[PathBuf]) -> MidiProfileCatalog {
    let mut found = Vec::new();
    let mut warnings = Vec::new();
    for folder in folders {
        read_folder(folder, &mut found, &mut warnings);
    }
    MidiProfileCatalog::new(found, warnings)
}

fn read_folder(
    folder: &Path,
    found: &mut Vec<MidiProfile>,
    warnings: &mut Vec<MidiProfileWarning>,
) {
    let other = |text| MidiProfileWarning {
        unreadable: None,
        text,
    };
    match std::fs::read_dir(folder) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
        Err(err) => {
            let folder = folder.display();
            return warnings.push(other(format!("Cannot read controllers in {folder}: {err}")));
        }
    }
    let mut here: HashMap<String, PathBuf> = HashMap::new();
    let mut walker = BoundedFileWalker::new(MAX_SCAN_ITEMS);
    let _ = walker.walk_root(folder, |path, _| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let lower = name.to_ascii_lowercase();
        // Finder and editors leave hidden files beside the real ones.
        if name.starts_with('.') || !lower.ends_with(".json") {
            return ControlFlow::Continue(());
        }
        let id = MidiProfile::id_for_file(&path);
        if !lower.ends_with(".midi.json") {
            warnings.push(other(format!(
                "Skipped controller {name}: rename it {id}.midi.json to use it"
            )));
            return ControlFlow::Continue(());
        }
        if let Some(first) = here.get(&id) {
            let first = first.display();
            warnings.push(other(format!(
                "Skipped controller {}: {first} has the same name",
                path.display()
            )));
            return ControlFlow::Continue(());
        }
        match load_midi_profile(&path) {
            Ok(profile) => found.push(profile),
            Err(err) => warnings.push(MidiProfileWarning {
                unreadable: Some(id.clone()),
                text: format!("Cannot read controller {name}: {}", err.root_cause()),
            }),
        }
        here.insert(id, path);
        ControlFlow::Continue(())
    });
    if walker.hit_item_limit {
        warnings.push(other(format!(
            "Stopped looking for controllers in {} after {MAX_SCAN_ITEMS} files",
            folder.display()
        )));
    }
}
