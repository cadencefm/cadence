//! Clean-room MIT ReBirth RB-338 `.rbs` binary parser and Cadence `graph::Project` importer.
//!
//! Supports both:
//! - ReBirth 2.0 IFF songs (`CAT .... RB40`, file versions 4.0, 4.1, and 4.2)
//! - ReBirth 1.x Standard MIDI File songs (`MThd` with 7-bit-packed `TinY` SysEx block)
//!
//! Converts an `.rbs` song into a validated unified [`cadence_core::graph::Project`]:
//! - `TB-303 A` and `TB-303 B` as `GroupScope::Poly { voices: 1, legato: true, glide_ms }`
//!   Acid sub-graphs (`Vco -> Filter(AcidLowPass) -> Vca` + `Env`s + curated `macro_pins`),
//!   preserving vintage filter decay scaling, mono slides, 2-step ties, and velocity accents
//! - `TR-808` and (on ReBirth 2.0) `TR-909` as `NodeBody::Split` + `GroupKind::Kit` sub-graphs
//!   resolved from [`SubgraphPresetCatalog`] with synthesized pad fallbacks and non-fatal notices
//!   when external preset files are absent, preserving `drum_midi`, accents, 909 sub-step flams,
//!   hat choke groups, and 808 voice-switch timelines
//! - `Synths` and `Drums` `Bus`es, `Echo` `Delay` return bus fed by post-fader `Send`
//!   `SmartWire`s, `Dist` `Drive`, rhythmic PCF `Filter`, channel/Master `Compressor`,
//!   reusable `Section`s connected by `ScoreEdge`s, global shuffle (`TransformOp::Swing`),
//!   `TransformOp::Transpose` motif sharing, and compressed `Curve -> SmartWire` automation

mod automation;
mod calibration;
mod controls;
mod convert;
mod drums;
mod mixer_fx;
mod model;
mod parse_iff;
mod parse_smf;
mod patterns;
mod sections;
mod tb303;

/// ReBirth RB-338 hardware patterns are fixed at 16 sixteenth-note steps per 4/4 bar.
pub(super) const RBS_STEPS_PER_BAR: usize = 16;

/// Maximum 16th-note steps in one 4/4 `NotesSpec` phrase (`MAX_BARS_PER_PATTERN * 16 = 512`).
pub(super) const RBS_MAX_PATTERN_STEPS: u16 =
    cadence_core::graph::MAX_BARS_PER_PATTERN * (RBS_STEPS_PER_BAR as u16);

#[cfg(test)]
mod tests;

pub use crate::presets::{SubgraphPresetCatalog, SubgraphPresetEntry};
pub use model::{
    DrumPattern, MixerChannelInit, MixerInit, RbsHeaderPreview, RbsImportSummary, RbsSong,
    RbsVersion, Tb303Device, Tb303Pattern, Tb303Step, Tr808Device, Tr909Device, TrackEvent,
};

use anyhow::{bail, ensure, Context, Result};
use cadence_core::config::UserConfig;
use cadence_core::graph::{NodeBody, Project};
use parse_iff::{parse_rbs_iff, peek_rbs_iff_header};
use parse_smf::{parse_rbs_1x_smf, peek_rbs_1x_header};
use std::path::Path;

pub(super) const TICKS_PER_BAR: u32 = 768;
pub(super) const POS_PER_BAR: u32 = 32; // 32nd-note resolution in TRAK chunks (2 positions per 16th step)
pub(super) const MAX_RBS_POS: u32 = 32_000; // 1000 bars × 32

#[inline]
pub(super) fn clamp_bpm(bpm: f64) -> f64 {
    if bpm.is_finite() {
        bpm.clamp(20.0, 300.0)
    } else {
        120.0
    }
}

/// Maximum `.rbs` file size accepted when reading from disk or memory (16 MiB).
pub const MAX_RBS_BYTES: u64 = 16 * 1024 * 1024;

#[inline]
fn check_rbs_byte_bounds(bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() as u64 <= MAX_RBS_BYTES,
        "ReBirth .rbs payload ({} bytes) exceeds {} byte limit",
        bytes.len(),
        MAX_RBS_BYTES
    );
    ensure!(
        bytes.len() >= 12,
        "File is too small to be a ReBirth .rbs song"
    );
    Ok(())
}

/// Inspect an `.rbs` file's header metadata quickly for UI previews without decoding
/// device patterns (`DEVL`) or full automation tracks (`TRKL` / MIDI CCs).
pub fn peek_rbs_header(path: &Path) -> Result<RbsHeaderPreview> {
    let bytes = cadence_core::store::read_bounded(path, MAX_RBS_BYTES)
        .with_context(|| format!("Failed to read ReBirth song {}", path.display()))?;
    let fallback = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ReBirth Song");
    peek_rbs_header_bytes(&bytes, fallback)
}

pub fn peek_rbs_header_bytes(bytes: &[u8], fallback: &str) -> Result<RbsHeaderPreview> {
    check_rbs_byte_bounds(bytes)?;
    if &bytes[0..4] == b"CAT " {
        peek_rbs_iff_header(bytes, fallback)
    } else if &bytes[0..4] == b"MThd" {
        peek_rbs_1x_header(bytes, fallback)
    } else {
        bail!("Unsupported .rbs header (expected IFF 'CAT RB40' or ReBirth 1.x 'MThd')");
    }
}

pub fn import_rbs_file(path: &Path) -> Result<(Project, RbsImportSummary)> {
    let catalog =
        SubgraphPresetCatalog::discover_default(&[], Some(path), &UserConfig::load_default());
    import_rbs_file_with_presets(path, &catalog)
}

pub fn import_rbs_file_with_presets(
    path: &Path,
    catalog: &SubgraphPresetCatalog,
) -> Result<(Project, RbsImportSummary)> {
    let bytes = cadence_core::store::read_bounded(path, MAX_RBS_BYTES)
        .with_context(|| format!("Failed to read ReBirth song {}", path.display()))?;
    let fallback = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ReBirth Song");
    import_rbs_bytes_with_presets(&bytes, fallback, catalog)
}

pub fn import_rbs_bytes(bytes: &[u8], fallback_title: &str) -> Result<(Project, RbsImportSummary)> {
    let catalog = SubgraphPresetCatalog::discover_default(&[], None, &UserConfig::load_default());
    import_rbs_bytes_with_presets(bytes, fallback_title, &catalog)
}

pub fn import_rbs_bytes_with_presets(
    bytes: &[u8],
    fallback_title: &str,
    catalog: &SubgraphPresetCatalog,
) -> Result<(Project, RbsImportSummary)> {
    check_rbs_byte_bounds(bytes)?;
    let song = parse_rbs(bytes)?;
    let bars = song.song_bars();
    let (project, automations, notices) = song.to_cadence_project_inner(fallback_title, catalog)?;
    let sections = project
        .graph
        .nodes()
        .values()
        .filter(|n| matches!(n.body, NodeBody::Section(_)))
        .count();
    let summary = RbsImportSummary {
        title: project.meta.title.clone(),
        version: song.version,
        bpm: project.meta.bpm,
        bars,
        song_mode: song.song_mode,
        nodes: project.graph.nodes().len(),
        wires: project.graph.wires().len(),
        groups: project.graph.groups().len(),
        sections,
        automations,
        notices,
    };
    Ok((project, summary))
}

/// Parse an `.rbs` binary stream (ReBirth 2.0 IFF `CAT RB40` or ReBirth 1.x `MThd`).
pub fn parse_rbs(bytes: &[u8]) -> Result<RbsSong> {
    check_rbs_byte_bounds(bytes)?;
    if &bytes[0..4] == b"CAT " {
        parse_rbs_iff(bytes)
    } else if &bytes[0..4] == b"MThd" {
        parse_rbs_1x_smf(bytes)
    } else {
        bail!("Unsupported .rbs header (expected IFF 'CAT RB40' or ReBirth 1.x 'MThd')");
    }
}

pub(super) fn read_u32_be(b: &[u8], off: usize) -> Result<u32> {
    let end = off
        .checked_add(4)
        .context("Arithmetic overflow reading big-endian u32")?;
    let slice = b
        .get(off..end)
        .context("Unexpected EOF reading big-endian u32")?;
    Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

pub(super) fn read_u16_be(b: &[u8], off: usize) -> Result<u16> {
    let end = off
        .checked_add(2)
        .context("Arithmetic overflow reading big-endian u16")?;
    let slice = b
        .get(off..end)
        .context("Unexpected EOF reading big-endian u16")?;
    Ok(u16::from_be_bytes([slice[0], slice[1]]))
}

pub(super) fn decode_zstring(slice: &[u8]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    // ReBirth songs use Mac/Windows-1252 / Latin-1 characters (such as `©`).
    slice[..end]
        .iter()
        .map(|&b| char::from(b))
        .collect::<String>()
        .trim()
        .to_string()
}

pub(super) fn sanitize_title_opt(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect::<String>()
        .trim()
        .to_string()
}

pub(super) fn sanitize_title(raw: &str, fallback: &str) -> String {
    let cleaned = sanitize_title_opt(raw);
    if cleaned.is_empty() {
        let fb = sanitize_title_opt(fallback);
        if fb.is_empty() {
            "ReBirth Song".into()
        } else {
            fb
        }
    } else {
        cleaned
    }
}
