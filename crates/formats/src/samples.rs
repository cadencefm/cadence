//! OS-backed sample root discovery for [`SampleLibrary`].
//!
//! Keeps host filesystem probing (`CADENCE_WORKSPACE_DIR`, `current_exe()`, `$HOME`,
//! `./samples`, `./factory-samples`) at the persistence/host edge rather than inside
//! pure `cadence-core`.

use cadence_core::config::UserConfig;
use cadence_core::sampler::SampleLibrary;
use cadence_core::store;
use std::path::{Path, PathBuf};

/// Source context for the self-contained example loaded when no project is supplied.
pub fn bundled_demo_project_path() -> PathBuf {
    let rel = Path::new("examples/demo/project.json");
    if let Some(root) = option_env!("CADENCE_WORKSPACE_DIR").filter(|s| !s.is_empty()) {
        let candidate = Path::new(root).join(rel);
        if candidate.exists() {
            return candidate;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(rel);
            if candidate.exists() {
                return candidate;
            }
        }
    }
    rel.to_path_buf()
}

/// Discover configured, workspace, bundled-demo, and user home sample roots on disk.
pub fn discover_samples_with_config(
    extra_dirs: &[PathBuf],
    project_path: Option<&Path>,
    user_cfg: &UserConfig,
) -> SampleLibrary {
    let mut roots: Vec<(Option<&str>, PathBuf)> = Vec::new();
    for dir in extra_dirs {
        roots.push((None, dir.clone()));
    }
    for raw_dir in &user_cfg.sample_dirs {
        let trimmed = raw_dir.trim();
        if !trimmed.is_empty() {
            roots.push((None, store::expand_tilde(trimmed)));
        }
    }
    roots.push((None, PathBuf::from("samples")));
    // External MIT factory kit samples (`./factory-samples`, workspace, or exe sibling).
    // Absent `factory-samples/` is silently skipped (graceful non-fatal missing-sample report).
    roots.push((Some("factory-samples"), PathBuf::from("factory-samples")));
    if let Some(ws) = option_env!("CADENCE_WORKSPACE_DIR").filter(|s| !s.is_empty()) {
        roots.push((
            Some("factory-samples"),
            Path::new(ws).join("factory-samples"),
        ));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            roots.push((Some("factory-samples"), dir.join("factory-samples")));
        }
    }
    // The bundled example remains available in the browser from any cwd.
    let demo_path = bundled_demo_project_path();
    if let Some(demo_dir) = demo_path.parent() {
        roots.push((Some("demo"), demo_dir.join("samples")));
    }
    if let Some(home) = store::home_dir() {
        for rel in [Path::new("Music").join("Samples"), PathBuf::from("Samples")] {
            let dir = home.join(rel);
            if dir.is_dir() {
                roots.push((None, dir));
            }
        }
    }
    SampleLibrary::from_prefixed_roots(&roots, Some(project_path.unwrap_or(&demo_path)), true)
}
