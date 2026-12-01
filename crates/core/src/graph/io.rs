//! Bounded atomic JSON persistence for [`Project`] and [`SubgraphPreset`] documents,
//! composing [`crate::store::read_bounded`] and [`crate::store::write_atomic`].

use crate::graph::project::{Project, SubgraphPreset};
use crate::store::{read_bounded, write_atomic};
use anyhow::{Context, Result};
use std::path::Path;

pub const MAX_PROJECT_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_SUBGRAPH_PRESET_BYTES: u64 = 512 * 1024;

/// Parse and validate a [`Project`] from UTF-8 JSON bytes (`#[serde(deny_unknown_fields)]`).
pub fn parse_project_json(bytes: &[u8]) -> Result<Project> {
    let project: Project =
        serde_json::from_slice(bytes).context("Parsing Project JSON document")?;
    project.validate()?;
    Ok(project)
}

/// Validate and serialize a [`Project`] to pretty-printed UTF-8 JSON ending with `\n`.
pub fn serialize_project_json(project: &Project) -> Result<Vec<u8>> {
    project.validate()?;
    let mut buf = serde_json::to_vec_pretty(project).context("Serializing Project JSON")?;
    buf.push(b'\n');
    Ok(buf)
}

/// Load and validate a [`Project`] from `path` within [`MAX_PROJECT_BYTES`].
pub fn load_project(path: &Path) -> Result<Project> {
    let bytes = read_bounded(path, MAX_PROJECT_BYTES)?;
    parse_project_json(&bytes).with_context(|| format!("Loading project {}", path.display()))
}

/// Validate and atomically write a [`Project`] to `path` within [`MAX_PROJECT_BYTES`].
pub fn save_project(path: &Path, project: &Project) -> Result<()> {
    project.validate()?;
    write_atomic(path, MAX_PROJECT_BYTES, |buf| {
        serde_json::to_writer_pretty(&mut *buf, project).context("Serializing Project JSON")?;
        buf.push(b'\n');
        Ok(())
    })
}

/// Parse and validate a [`SubgraphPreset`] from UTF-8 JSON bytes (`#[serde(deny_unknown_fields)]`).
pub fn parse_preset_json(bytes: &[u8]) -> Result<SubgraphPreset> {
    let preset: SubgraphPreset =
        serde_json::from_slice(bytes).context("Parsing SubgraphPreset JSON")?;
    preset.validate()?;
    Ok(preset)
}

/// Validate and serialize a [`SubgraphPreset`] to pretty-printed UTF-8 JSON ending with `\n`.
pub fn serialize_preset_json(preset: &SubgraphPreset) -> Result<Vec<u8>> {
    preset.validate()?;
    let mut buf = serde_json::to_vec_pretty(preset).context("Serializing SubgraphPreset JSON")?;
    buf.push(b'\n');
    Ok(buf)
}

/// Load and validate a [`SubgraphPreset`] from `path` within [`MAX_SUBGRAPH_PRESET_BYTES`].
pub fn load_preset(path: &Path) -> Result<SubgraphPreset> {
    let bytes = read_bounded(path, MAX_SUBGRAPH_PRESET_BYTES)?;
    parse_preset_json(&bytes).with_context(|| format!("Loading preset {}", path.display()))
}

/// Validate and atomically write a [`SubgraphPreset`] to `path` within [`MAX_SUBGRAPH_PRESET_BYTES`].
pub fn save_preset(path: &Path, preset: &SubgraphPreset) -> Result<()> {
    preset.validate()?;
    write_atomic(path, MAX_SUBGRAPH_PRESET_BYTES, |buf| {
        serde_json::to_writer_pretty(&mut *buf, preset)
            .context("Serializing SubgraphPreset JSON")?;
        buf.push(b'\n');
        Ok(())
    })
}
