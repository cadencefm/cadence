//! Encode and stage a complete portable project before publishing its directory.

use crate::filter_grooves::write_filter_grooves_json;
use crate::project::write_document_json;
use anyhow::{ensure, Context, Result};
use cadence_core::assets::PortableBundle;
use cadence_core::store::{publish_directory, sync_directory, BundleReport, MAX_PROJECT_BYTES};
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

pub fn save_portable_bundle(bundle: &PortableBundle, target_dir: &Path) -> Result<BundleReport> {
    let bytes = encode_document(bundle)?;
    let groove_bytes = if bundle.grooves().is_empty() {
        None
    } else {
        Some(write_filter_grooves_json(bundle.grooves())?)
    };
    publish_directory(target_dir, |stage| {
        let samples = PortableBundle::samples_dir(stage);
        fs::create_dir(&samples)?;
        for (source, name) in bundle.files() {
            stage_sample(source, &samples.join(name))
                .with_context(|| format!("Bundling sample {}", source.display()))?;
        }
        sync_directory(&samples);
        if let Some(ref grooves) = groove_bytes {
            let presets = PortableBundle::presets_dir(stage);
            fs::create_dir(&presets)?;
            let mut file = File::create_new(PortableBundle::grooves_path(stage))?;
            file.write_all(grooves)?;
            file.sync_all()?;
            sync_directory(&presets);
        }
        let mut project = File::create_new(PortableBundle::project_path(stage))?;
        project.write_all(&bytes)?;
        project.sync_all()?;
        Ok(bundle.report(target_dir))
    })
}
