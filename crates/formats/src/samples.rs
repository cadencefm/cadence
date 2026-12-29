//! OS-backed sample root discovery for [`SampleLibrary`].
//!
//! Keeps host filesystem probing (`CADENCE_WORKSPACE_DIR`, `current_exe()`, `$HOME`,
//! `./samples`, `./factory-samples`) at the persistence/host edge rather than inside
//! pure `cadence-core`.

use cadence_core::config::UserConfig;
use cadence_core::sampler::SampleLibrary;
use cadence_core::store;
use std::path::{Path, PathBuf};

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
    roots.push((Some("factory-samples"), PathBuf::from("factory-samples")));
    let bundled = crate::resources::bundled_root().unwrap_or_default();
    roots.push((Some("factory-samples"), bundled.join("factory-samples")));
    let afterglow = bundled.join("examples/afterglow");
    roots.push((Some("afterglow"), afterglow.join("samples")));
    if let Some(home) = store::home_dir() {
        for rel in [Path::new("Music").join("Samples"), PathBuf::from("Samples")] {
            let dir = home.join(rel);
            if dir.is_dir() {
                roots.push((None, dir));
            }
        }
    }
    let example_path = afterglow.join("project.json");
    SampleLibrary::from_prefixed_roots(&roots, Some(project_path.unwrap_or(&example_path)), true)
}
