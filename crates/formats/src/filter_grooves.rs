//! On-disk JSON persistence and root discovery for external rhythmic filter grooves
//! (`presets/filter_grooves.json`).

use crate::dto::config::{FilterEnvPresetDto, FilterGrooveFileDto};
use anyhow::{ensure, Context, Result};
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::{FilterEnvPreset, FilterGrooveCatalog, GrooveBankRef};
use cadence_core::store;
use std::path::{Path, PathBuf};

/// The most bytes a groove bank file has.
pub const MAX_FILTER_GROOVES_BYTES: u64 = 512 * 1024;

/// Parse and validate a `filter_grooves.json` payload directly from memory.
pub fn parse_filter_grooves_json(bytes: &[u8]) -> Result<FilterGrooveCatalog> {
    ensure!(
        bytes.len() as u64 <= MAX_FILTER_GROOVES_BYTES,
        "Filter groove bank exceeds {MAX_FILTER_GROOVES_BYTES} byte limit"
    );
    let doc: FilterGrooveFileDto =
        serde_json::from_slice(bytes).context("Parsing filter grooves JSON")?;
    ensure!(
        doc.version == 1,
        "Unsupported filter grooves version {}",
        doc.version
    );
    let grooves: Vec<FilterEnvPreset> = doc.grooves.into_iter().map(Into::into).collect();
    FilterGrooveCatalog::from_grooves(grooves)
}

fn serialize_validated(validated: &[FilterEnvPreset]) -> Result<Vec<u8>> {
    let doc = FilterGrooveFileDto {
        version: 1,
        grooves: validated.iter().map(FilterEnvPresetDto::from).collect(),
    };
    let mut bytes = serde_json::to_vec_pretty(&doc).context("Serializing filter grooves")?;
    bytes.push(b'\n');
    ensure!(
        bytes.len() as u64 <= MAX_FILTER_GROOVES_BYTES,
        "Serialized filter groove bank exceeds {MAX_FILTER_GROOVES_BYTES} byte limit"
    );
    Ok(bytes)
}

/// Validate, sort, and serialize a multi-groove bank to pretty JSON bytes with trailing newline.
pub fn write_filter_grooves_json(grooves: &[FilterEnvPreset]) -> Result<Vec<u8>> {
    let validated = FilterGrooveCatalog::from_grooves(grooves.to_vec())?;
    serialize_validated(validated.grooves())
}

/// Load and validate a `filter_grooves.json` file from disk.
pub fn load_filter_grooves_file(path: &Path) -> Result<FilterGrooveCatalog> {
    let bytes = store::read_bounded(path, MAX_FILTER_GROOVES_BYTES)?;
    let catalog = parse_filter_grooves_json(&bytes)
        .with_context(|| format!("Parsing filter grooves {}", path.display()))?;
    Ok(catalog.with_source_path(path.to_path_buf()))
}

/// Validate and atomically publish a bank under the caller's write authority.
pub fn save_filter_grooves_file(
    path: &Path,
    grooves: &[FilterEnvPreset],
    mode: store::WriteMode,
) -> Result<FilterGrooveCatalog> {
    let catalog = FilterGrooveCatalog::from_grooves(grooves.to_vec())?;
    let bytes = serialize_validated(catalog.grooves())?;
    store::publish_atomic_bytes(path, MAX_FILTER_GROOVES_BYTES, &bytes, mode)?;
    Ok(catalog.with_source_path(path.to_path_buf()))
}

/// Search `roots` in priority order for `filter_grooves.json`.
/// Never fails if the file is missing or unreadable; records corrupt/unreadable
/// diagnostics in `catalog.warnings()` and falls back cleanly.
pub fn load_filter_grooves_from_roots(roots: &[PathBuf]) -> FilterGrooveCatalog {
    FilterGrooveCatalog::discover_with(
        roots,
        |path| path.is_file().then(|| load_filter_grooves_file(path)),
        FilterGrooveCatalog::empty,
    )
}

/// Resolve an explicit project [`GrooveBankRef`] first, then search `roots` in priority order.
pub fn load_filter_grooves_for_project(
    bank_ref: Option<&GrooveBankRef>,
    asset_base: &Path,
    roots: &[PathBuf],
) -> FilterGrooveCatalog {
    FilterGrooveCatalog::discover_for_project(
        bank_ref,
        asset_base,
        roots,
        |path| path.is_file().then(|| load_filter_grooves_file(path)),
        FilterGrooveCatalog::empty,
    )
}

/// Discover `filter_grooves.json` across default preset roots cleanly.
pub fn discover_filter_grooves(
    project_path: Option<&Path>,
    config: &UserConfig,
) -> FilterGrooveCatalog {
    let roots = crate::presets::default_preset_roots(&[], project_path, config);
    load_filter_grooves_from_roots(&roots)
}

/// Discover filter grooves for a specific loaded project (honoring `project.groove_bank` first).
pub fn discover_filter_grooves_for_project(
    bank_ref: Option<&GrooveBankRef>,
    project_path: Option<&Path>,
    config: &UserConfig,
) -> FilterGrooveCatalog {
    let roots = crate::presets::default_preset_roots(&[], project_path, config);
    let asset_base = project_path
        .and_then(|p| p.parent())
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    load_filter_grooves_for_project(bank_ref, asset_base, &roots)
}
