//! Encode and stage a complete portable project before publishing its directory.

use crate::project::write_document_json;
use anyhow::{ensure, Context, Result};
use cadence_core::assets::PortableBundle;
use cadence_core::store::{BundleReport, MAX_PROJECT_BYTES};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

pub fn encode_document(bundle: &PortableBundle) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    write_document_json(&mut bytes, bundle.project(), bundle.flags())?;
    ensure!(
        bytes.len() as u64 <= MAX_PROJECT_BYTES,
        "Bundled project exceeds {MAX_PROJECT_BYTES} bytes"
    );
    Ok(bytes)
}

fn stage_sample(source: &Path, target: &Path) -> Result<()> {
    let input = File::open(source)?;
    let metadata = input.metadata()?;
    ensure!(metadata.is_file(), "Expected a regular sample file");
    PortableBundle::validate_sample_size(metadata.len())?;
    let mut output = File::create_new(target)?;
    let copied = io::copy(&mut input.take(metadata.len() + 1), &mut output)?;
    ensure!(
        copied == metadata.len(),
        "Sample changed length during export"
    );
    output.sync_all()?;
    Ok(())
}

/// A native folder picker may supply an existing empty directory. Never
/// merge with the contents of a different project or follow a directory link.
fn check_destination(target: &Path) -> Result<()> {
    match fs::symlink_metadata(target) {
        Ok(meta) => ensure!(
            meta.is_dir() && fs::read_dir(target)?.next().is_none(),
            "Choose a new or empty folder for the bundle: {}",
            target.display()
        ),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    Ok(())
}

pub fn save_portable_bundle(bundle: &PortableBundle, target_dir: &Path) -> Result<BundleReport> {
    let name = target_dir
        .file_name()
        .context("Choose a new or empty folder for the bundle")?;
    let bytes = encode_document(bundle)?;
    let parent = target_dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let parent = parent.canonicalize()?;
    let target = parent.join(name);
    check_destination(&target)?;

    // A sibling lives on the same volume. All writes and validation can fail
    // without exposing a partial package at the requested name.
    let stage = tempfile::Builder::new()
        .prefix(".cadence-bundle-")
        .tempdir_in(&parent)?;
    let samples = PortableBundle::samples_dir(stage.path());
    fs::create_dir(&samples)?;
    for (source, name) in bundle.files() {
        stage_sample(source, &samples.join(name))
            .with_context(|| format!("Bundling sample {}", source.display()))?;
    }
    let mut project = File::create_new(PortableBundle::project_path(stage.path()))?;
    project.write_all(&bytes)?;
    project.sync_all()?;
    drop(project);

    // Directory rename cannot replace a nonempty directory or a file, even
    // if another writer creates the destination after the initial check.
    fs::rename(stage.path(), &target)
        .with_context(|| format!("Publishing bundle at {}", target.display()))?;
    let _ = stage.keep();
    Ok(bundle.report(target_dir))
}
