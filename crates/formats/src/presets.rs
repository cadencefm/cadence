//! On-disk JSON persistence and directory discovery for [`RackPreset`] and [`PresetCatalog`].

use crate::dto::rack::RackPresetDto;
use anyhow::{Context, Result};
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::is_filter_groove_bank_path;
use cadence_core::presets::{preset_id_from_path, PresetCatalog, PresetEntry, RackPreset};
use cadence_core::store;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The most bytes a preset file has: enough for a rack of 32 zones.
pub const MAX_PRESET_BYTES: u64 = 512 * 1024;

/// The version a preset file states.
pub const RACK_PRESET_VERSION: u32 = 1;

const MAX_PRESET_FILES: usize = 2_048;
const MAX_PRESET_SCAN_ITEMS: usize = 16_384;

/// Parse and validate a [`RackPreset`] from JSON bytes.
pub fn parse_preset_json(bytes: &[u8]) -> Result<RackPreset> {
    let dto: RackPresetDto =
        serde_json::from_slice(bytes).context("Invalid Instrument preset document")?;
    let preset = RackPreset::try_from(dto)?;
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

/// Validate and atomically replace an explicitly selected Rack preset file.
pub fn save_preset(path: &Path, preset: &RackPreset) -> Result<()> {
    let bytes = write_preset_json(preset)?;
    store::write_atomic_bytes(path, MAX_PRESET_BYTES, &bytes)
        .with_context(|| format!("Saving preset {}", path.display()))
}

fn push_builtin_preset_roots(push_unique: &mut impl FnMut(PathBuf)) {
    push_unique(PathBuf::from("presets"));
    if let Some(root) = crate::resources::bundled_root() {
        push_unique(root.join("presets"));
    }
}

/// Resolve local/bundled preset root directories without touching host user config (`$HOME`):
/// 1. `<project_dir>/presets`
/// 2. `./presets`
/// 3. `presets` from the installed data tree or development workspace
pub fn bundled_preset_roots(project_path: Option<&Path>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push_unique = |candidate: PathBuf| {
        let resolved = candidate.canonicalize().unwrap_or(candidate);
        if resolved.is_dir() && !roots.iter().any(|r| r == &resolved) {
            roots.push(resolved);
        }
    };
    if let Some(proj) = project_path {
        if let Some(parent) = proj.parent().filter(|p| !p.as_os_str().is_empty()) {
            push_unique(parent.join("presets"));
        }
    }
    push_builtin_preset_roots(&mut push_unique);
    roots
}

/// Resolve prioritized existing preset root directories:
/// 1. `<project_dir>/presets`
/// 2. Explicit `extra_dirs`
/// 3. `UserConfig.preset_dirs`
/// 4. `<user_config_dir>/presets`
/// 5. `./presets`
/// 6. `presets` from the installed data tree or development workspace
pub fn default_preset_roots(
    extra_dirs: &[PathBuf],
    project_path: Option<&Path>,
    config: &UserConfig,
) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push_unique = |candidate: PathBuf| {
        let resolved = candidate.canonicalize().unwrap_or(candidate);
        if resolved.is_dir() && !roots.iter().any(|r| r == &resolved) {
            roots.push(resolved);
        }
    };
    if let Some(proj) = project_path {
        if let Some(parent) = proj.parent().filter(|p| !p.as_os_str().is_empty()) {
            push_unique(parent.join("presets"));
        }
    }
    for dir in extra_dirs {
        push_unique(dir.clone());
    }
    for dir in &config.preset_dirs {
        if !dir.trim().is_empty() {
            push_unique(store::expand_tilde(dir));
        }
    }
    if let Some(cfg_dir) = crate::config::default_config_dir() {
        push_unique(cfg_dir.join("presets"));
    }
    push_builtin_preset_roots(&mut push_unique);
    roots
}

/// Discover and scan all default preset roots cleanly. Never fails if directories are missing.
pub fn discover_presets(
    extra_dirs: &[PathBuf],
    project_path: Option<&Path>,
    config: &UserConfig,
) -> PresetCatalog {
    let roots = default_preset_roots(extra_dirs, project_path, config);
    discover_from_roots(&roots)
}

/// Scan ONLY the explicitly supplied root directories. Missing roots are ignored cleanly.
pub fn discover_from_roots(roots: &[PathBuf]) -> PresetCatalog {
    discover_from_roots_with_limits(roots, MAX_PRESET_FILES, MAX_PRESET_SCAN_ITEMS)
}

/// Presets and groove banks share search roots. Reuse the bounded bytes for
/// File Hub identification only when the preset decoder rejected the file.
fn catalog_preset(path: &Path) -> Result<Option<RackPreset>> {
    use store::FileMetadataSummary::{FilterGrooveBank, Unknown, Unparseable};

    let bytes = store::read_bounded(path, MAX_PRESET_BYTES)?;
    match parse_preset_json(&bytes) {
        Ok(preset) => Ok(Some(preset)),
        Err(error) => match crate::preview::peek_json_summary(&bytes) {
            FilterGrooveBank { .. } => Ok(None),
            Unknown | Unparseable if is_filter_groove_bank_path(path) => Ok(None),
            _ => Err(error),
        },
    }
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
            if !is_json {
                return std::ops::ControlFlow::Continue(());
            }
            if entries.len() >= max_files {
                hit_file_limit = true;
                return std::ops::ControlFlow::Break(());
            }
            match catalog_preset(&child) {
                Ok(None) => {}
                Ok(Some(preset)) => {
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
