//! On-disk JSON persistence and directory discovery for [`RackPreset`] and [`PresetCatalog`].

use crate::dto::rack::RackPresetDto;
use anyhow::{Context, Result};
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::is_filter_groove_bank_path;
use cadence_core::presets::{
    preset_id_from_path, PresetCatalog, PresetEntry, RackPreset, MAX_PRESET_BYTES,
};
use cadence_core::store;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const MAX_PRESET_FILES: usize = 2_048;
const MAX_PRESET_SCAN_ITEMS: usize = 16_384;

/// Parse and validate a [`RackPreset`] from JSON bytes.
pub fn parse_preset_json(bytes: &[u8]) -> Result<RackPreset> {
    let dto: RackPresetDto =
        serde_json::from_slice(bytes).context("Invalid Instrument preset document")?;
    let preset = RackPreset::from(dto);
    preset.validate()?;
    Ok(preset)
}

/// Validate and serialize a [`RackPreset`] to pretty JSON bytes with a trailing newline.
pub fn write_preset_json(preset: &RackPreset) -> Result<Vec<u8>> {
    preset.validate()?;
    let dto = RackPresetDto::from(preset);
    let mut buf = serde_json::to_vec_pretty(&dto)?;
    buf.push(b'\n');
    Ok(buf)
}

/// Read, parse, and validate a [`RackPreset`] from disk with bounded size limits.
pub fn load_preset(path: &Path) -> Result<RackPreset> {
    let bytes = store::read_bounded(path, MAX_PRESET_BYTES)?;
    parse_preset_json(&bytes)
}

/// Validate and atomically save a [`RackPreset`] to disk.
pub fn save_preset(path: &Path, preset: &RackPreset) -> Result<()> {
    let bytes = write_preset_json(preset)?;
    store::write_atomic_bytes(path, MAX_PRESET_BYTES, &bytes)
        .with_context(|| format!("Saving preset {}", path.display()))
}

/// Discover and scan all default preset roots cleanly. Never fails if directories are missing.
pub fn discover_presets(
    extra_dirs: &[PathBuf],
    project_path: Option<&Path>,
    config: &UserConfig,
) -> PresetCatalog {
    let roots = PresetCatalog::default_roots(extra_dirs, project_path, config);
    discover_from_roots(&roots)
}

/// Scan ONLY the explicitly supplied root directories. Missing roots are ignored cleanly.
pub fn discover_from_roots(roots: &[PathBuf]) -> PresetCatalog {
    discover_from_roots_with_limits(roots, MAX_PRESET_FILES, MAX_PRESET_SCAN_ITEMS)
}

/// Scan explicit roots with custom file/item limits (useful for bounded-scan tests).
pub fn discover_from_roots_with_limits(
    roots: &[PathBuf],
    max_files: usize,
    max_items: usize,
) -> PresetCatalog {
    let mut unique_roots = Vec::new();
    for root in roots {
        let resolved = root.canonicalize().unwrap_or_else(|_| root.clone());
        if resolved.is_dir() && !unique_roots.iter().any(|r| r == &resolved) {
            unique_roots.push(resolved);
        }
    }

    let mut entries = Vec::new();
    let mut warnings = Vec::new();
    let mut walker = store::BoundedFileWalker::new(max_items);
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut hit_file_limit = false;

    for root in &unique_roots {
        let flow = walker.walk_root(root, |child, _canonical| {
            let is_json = child
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("json"));
            if !is_json || is_filter_groove_bank_path(&child) {
                return std::ops::ControlFlow::Continue(());
            }
            if entries.len() >= max_files {
                hit_file_limit = true;
                return std::ops::ControlFlow::Break(());
            }
            match load_preset(&child) {
                Ok(preset) => {
                    let id = preset_id_from_path(&child);
                    if seen_ids.insert(id.clone()) {
                        entries.push(PresetEntry {
                            id,
                            name: preset.name,
                            category: preset.category,
                            path: child,
                            patch: preset.patch,
                        });
                    }
                }
                Err(err) => {
                    warnings.push(format!(
                        "Skipped invalid preset {}: {err:#}",
                        child.display()
                    ));
                }
            }
            std::ops::ControlFlow::Continue(())
        });
        if flow.is_break() {
            break;
        }
    }

    if hit_file_limit {
        warnings.push(format!(
            "Preset catalog reached limit ({max_files} presets)"
        ));
    } else if walker.hit_item_limit {
        warnings.push(format!("Preset scan reached item limit ({max_items})"));
    }

    PresetCatalog::from_entries(unique_roots, entries, warnings)
}
