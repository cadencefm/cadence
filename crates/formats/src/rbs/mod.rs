//! Clean-room MIT ReBirth RB-338 `.rbs` binary parser and Cadence `Project` importer.
//!
//! Supports both:
//! - ReBirth 2.0 IFF songs (`CAT .... RB40`, file versions 4.0, 4.1, and 4.2)
//! - ReBirth 1.x Standard MIDI File songs (`MThd` with 7-bit-packed `TinY` SysEx block)
//!
//! Converts an `.rbs` song into a clean, validated native Cadence `Project`:
//! - 3 instruments & 3 lanes on ReBirth 1.x (`TB-303 A`, `TB-303 B`, `TR-808`), or 4 on
//!   ReBirth 2.0 (adding `TR-909`), built as `RackPatch` Acid TB-303 synths (`AcidLowPass`
//!   with velocity accent & `panel_pins`) and multi-zone drum `Rack` kits indexed by `drum_midi`
//! - Deduplicated shared `Node`s, `TransformOp::Transpose` sharing for transposed 303 motifs,
//!   full non-empty bank `lane.launch` slots, fixed `Pitch::Midi` drum notes with BPM-calibrated
//!   sub-step TR-909 flams inside flat `NodeBody::Notes`, and Global Shuffle via `TransformOp::Swing`
//! - `Synths` and `Drums` Group busses, `Echo` Return bus driven via standard post-insert
//!   `ChannelSend` + `ParamAddress::Send`, `Drive`, Pattern Controlled Filter (`Filter`),
//!   and Master/channel `Compressor`
//! - Musical form detection with loop-region preservation, reusable deduplicated `Section`
//!   definitions placed as `SectionInstance`s (using relative `Item::Play` / `Item::Silence`),
//!   event-driven sub-bar Song Mode placements with cross-bar TB-303 slide lookahead, and live
//!   Master/channel mute & gain, knob/`ChannelParam::Pan`/`ParamAddress::Send`/FX `Values`
//!   automation curves (leaving `macros` empty so direct Instrument/Effect knob edits take effect
//!   immediately)

mod automation;
mod calibration;
mod controls;
mod convert;
mod model;
mod parse_iff;
mod parse_smf;
mod patterns;
mod sections;

/// ReBirth RB-338 hardware patterns are fixed at 16 sixteenth-note steps per 4/4 bar.
pub(super) const RBS_STEPS_PER_BAR: usize = 16;

#[cfg(test)]
mod tests;

pub use model::{
    DrumPattern, MixerChannelInit, MixerInit, RbsHeaderPreview, RbsImportSummary, RbsSong,
    RbsVersion, Tb303Device, Tb303Pattern, Tb303Step, Tr808Device, Tr909Device, TrackEvent,
    RBS_PATTERN_COUNT,
};

use anyhow::{bail, ensure, Context, Result};
use cadence_core::material::Project;
use cadence_core::presets::PresetCatalog;
use parse_iff::{parse_rbs_iff, peek_rbs_iff_header};
use parse_smf::{parse_rbs_1x_smf, peek_rbs_1x_header};
use std::path::{Path, PathBuf};

pub(super) const TICKS_PER_BAR: u32 = 768;
pub(super) const POS_PER_BAR: u32 = 32; // 32nd-note resolution in TRAK chunks (2 positions per 16th step)
pub(super) const MAX_RBS_POS: u32 = 32_000; // 1000 bars × 32

#[inline]
pub(super) fn clamp_bpm(bpm: f64) -> f64 {
    let bounds = cadence_core::material::TEMPO_BPM;
    bpm.clamp(*bounds.start(), *bounds.end())
}

/// Maximum `.rbs` payload size accepted when reading from disk or memory (16 MiB).
pub const MAX_RBS_BYTES: u64 = 16 * 1024 * 1024;

/// Scan only local/bundled preset roots without touching host user config (`$HOME`),
/// keeping convenience byte/file import wrappers deterministic and isolated.
pub(super) fn bundled_preset_catalog(project_path: Option<&Path>) -> PresetCatalog {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(proj) = project_path {
        if let Some(parent) = proj.parent().filter(|p| !p.as_os_str().is_empty()) {
            roots.push(parent.join("presets"));
        }
    }
    roots.push(PathBuf::from("presets"));
    if let Some(ws) = option_env!("CADENCE_WORKSPACE_DIR").filter(|s| !s.is_empty()) {
        roots.push(Path::new(ws).join("presets"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            roots.push(dir.join("presets"));
        }
    }
    PresetCatalog::from_roots(&roots)
}

fn ensure_rbs_bounds(bytes: &[u8]) -> Result<()> {
    ensure!(
        (bytes.len() as u64) <= MAX_RBS_BYTES,
        "ReBirth .rbs payload ({} bytes) exceeds maximum allowed size ({MAX_RBS_BYTES} bytes)",
        bytes.len()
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
    ensure_rbs_bounds(bytes)?;
    if &bytes[0..4] == b"CAT " {
        peek_rbs_iff_header(bytes, fallback)
    } else if &bytes[0..4] == b"MThd" {
        peek_rbs_1x_header(bytes, fallback)
    } else {
        bail!("Unsupported .rbs header (expected IFF 'CAT RB40' or ReBirth 1.x 'MThd')");
    }
}

/// Import an `.rbs` file using local/bundled presets (pass an explicit `PresetCatalog`
/// via [`import_rbs_file_with_presets`] to include user-configured preset directories).
pub fn import_rbs_file(path: &Path) -> Result<(Project, RbsImportSummary)> {
    let catalog = bundled_preset_catalog(Some(path));
    import_rbs_file_with_presets(path, &catalog)
}

pub fn import_rbs_file_with_presets(
    path: &Path,
    catalog: &PresetCatalog,
) -> Result<(Project, RbsImportSummary)> {
    let bytes = cadence_core::store::read_bounded(path, MAX_RBS_BYTES)
        .with_context(|| format!("Failed to read ReBirth song {}", path.display()))?;
    let fallback = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ReBirth Song");
    import_rbs_bytes_with_presets(&bytes, fallback, catalog)
}

/// Import an in-memory `.rbs` byte slice using local/bundled presets (pass an explicit
/// `PresetCatalog` via [`import_rbs_bytes_with_presets`] to include user preset directories).
pub fn import_rbs_bytes(bytes: &[u8], fallback_title: &str) -> Result<(Project, RbsImportSummary)> {
    let catalog = bundled_preset_catalog(None);
    import_rbs_bytes_with_presets(bytes, fallback_title, &catalog)
}

pub fn import_rbs_bytes_with_presets(
    bytes: &[u8],
    fallback_title: &str,
    catalog: &PresetCatalog,
) -> Result<(Project, RbsImportSummary)> {
    let song = parse_rbs(bytes)?;
    let (project, notices) = song.to_cadence_project_with_presets(fallback_title, catalog)?;
    let placements: usize = project
        .lanes
        .iter()
        .map(|l| l.placements.len())
        .sum::<usize>()
        + project
            .sheet_items()
            .filter(|item| !item.is_silence())
            .count();
    let summary = RbsImportSummary {
        title: project.title.clone(),
        version: song.version,
        bpm: project.bpm,
        bars: project.bars,
        song_mode: song.song_mode,
        nodes: project.nodes.len(),
        placements,
        modulations: project.modulations.len(),
        notices,
    };
    Ok((project, summary))
}

/// Parse an `.rbs` binary stream (ReBirth 2.0 IFF `CAT RB40` or ReBirth 1.x `MThd`).
pub fn parse_rbs(bytes: &[u8]) -> Result<RbsSong> {
    ensure_rbs_bounds(bytes)?;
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
        .context("Offset overflow reading big-endian u32")?;
    let slice = b
        .get(off..end)
        .context("Unexpected EOF reading big-endian u32")?;
    Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

pub(super) fn read_u16_be(b: &[u8], off: usize) -> Result<u16> {
    let end = off
        .checked_add(2)
        .context("Offset overflow reading big-endian u16")?;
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
