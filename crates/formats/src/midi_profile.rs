//! On-disk JSON persistence and discovery for [`MidiProfile`] (`.midi.json`).

use crate::dto::config::MidiProfileDto;
use anyhow::{Context, Result};
use cadence_core::midi_map::{
    MidiProfile, MidiProfileCatalog, MidiProfileFind, MAX_MIDI_PROFILE_BYTES,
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

/// Look in the musician's `controllers` folder, beside their configuration, and then in the one
/// that ships with Cadence.
pub fn discover_midi_profiles() -> MidiProfileCatalog {
    let controllers = |root: PathBuf| root.join("controllers");
    let own = crate::config::default_config_dir().map(controllers);
    let shipped = crate::resources::bundled_root().map(controllers);
    let finds: Vec<_> = [&own, &shipped]
        .into_iter()
        .flatten()
        .flat_map(|folder| find_midi_profiles(folder))
        .collect();
    MidiProfileCatalog::new(own, finds)
}

/// Read every `.midi.json` file under `folder`. A missing folder holds none.
pub fn find_midi_profiles(folder: &Path) -> Vec<MidiProfileFind> {
    let mut finds = Vec::new();
    match std::fs::read_dir(folder) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return finds,
        Err(err) => {
            let reason = format!("Cannot read controllers in {}: {err}", folder.display());
            let folder = folder.to_owned();
            return vec![MidiProfileFind::UnreadableFolder { folder, reason }];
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
            finds.push(MidiProfileFind::Skipped(format!(
                "Skipped controller {name}: rename it {id}.midi.json to use it"
            )));
            return ControlFlow::Continue(());
        }
        if let Some(first) = here.get(&id) {
            finds.push(MidiProfileFind::Skipped(format!(
                "Skipped controller {}: {} has the same name",
                path.display(),
                first.display()
            )));
            return ControlFlow::Continue(());
        }
        let file = path.clone();
        finds.push(match load_midi_profile(&path) {
            Ok(profile) => MidiProfileFind::Profile { file, profile },
            Err(err) => MidiProfileFind::UnreadableFile {
                reason: format!("Cannot read controller {name}: {}", err.root_cause()),
                file,
            },
        });
        here.insert(id, path);
        ControlFlow::Continue(())
    });
    if walker.hit_item_limit {
        finds.push(MidiProfileFind::Skipped(format!(
            "Stopped looking for controllers in {} after {MAX_SCAN_ITEMS} files",
            folder.display()
        )));
    }
    finds
}
