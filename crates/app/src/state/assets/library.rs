//! Indexed samples and decoded buffers are updated through one catalog.
use super::AssetCatalogs;
use crate::{App, HostIo};
use anyhow::{ensure, Context, Result};
use cadence_core::sampler::{GeneratedSample, SampleData, SampleEntry, SampleLibrary};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

impl App {
    pub(crate) fn check_generated_output(&self, path: &Path) -> Result<()> {
        ensure!(
            self.resolve_output_path(path)? == path,
            "Generated audio path is redirected: {}",
            path.display()
        );
        Ok(())
    }

    pub(crate) fn prepare_generated_wav(
        &self,
        path: &Path,
        locator: &str,
    ) -> Result<GeneratedSample> {
        self.check_generated_output(path)?;
        let sample = self
            .io
            .load_sample_file(path, Some(locator.to_owned()))
            .with_context(|| format!("Loading generated WAV {}", path.display()))?;
        ensure!(
            sample.resolved_path == path && sample.path_label == locator,
            "Decoded sample does not match {}",
            path.display()
        );
        GeneratedSample::new(self.doc.asset_base(), sample)
    }
}

impl AssetCatalogs {
    pub fn visible_samples(&self) -> impl Iterator<Item = (usize, &SampleEntry)> {
        self.library.visible_entries()
    }
    pub fn sample_count(&self) -> usize {
        self.library.total_count()
    }
    pub(crate) fn filtered_sample_count(&self) -> usize {
        self.library.filtered_count()
    }
    pub(crate) fn sample_query(&self) -> &str {
        &self.library.query
    }
    pub(crate) fn sample_cursor(&self) -> usize {
        self.library.cursor
    }

    /// Rebuilding the filtered list keeps an exact file selected even when its row changes.
    pub(super) fn update_library(&mut self, update: impl FnOnce(&mut SampleLibrary)) {
        let path = self
            .library
            .selected_entry()
            .map(|entry| entry.path.clone());
        self.sample_rows.invalidate();
        update(&mut self.library);
        let row = path.and_then(|path| {
            self.library
                .visible_entries()
                .find(|(_, e)| e.path == path)
                .map(|(row, _)| row)
        });
        self.library.cursor = row.unwrap_or(0);
    }

    pub(crate) fn rediscover_samples(
        &mut self,
        io: &dyn HostIo,
        project: &Path,
        config: &cadence_core::config::UserConfig,
    ) {
        self.cancel_sample_selection();
        self.sample_rows.invalidate();
        self.library = self
            .sample_roots
            .discover(io, project, self.catalogs.base(), config);
    }

    pub(crate) fn invalidate_samples(&mut self) {
        self.cancel_sample_selection();
        self.library.invalidate_decoded_cache();
    }

    pub(crate) fn load_sample(
        &mut self,
        io: &dyn HostIo,
        locator: &str,
        reload: bool,
    ) -> Result<Arc<SampleData>> {
        let is_file = |p: &Path| io.is_file(p);
        let canonicalize = |p: &Path| io.canonicalize(p);
        let load = |p: &Path, label| io.load_sample_file(p, label);
        if reload {
            self.library
                .reload_with(locator, is_file, canonicalize, load)
        } else {
            self.library.load_with(locator, is_file, canonicalize, load)
        }
    }

    pub(crate) fn register_generated(&mut self, sample: GeneratedSample) {
        self.update_library(|library| library.register_generated(sample));
    }
    pub(crate) fn resolve_sample_path(&self, io: &dyn HostIo, locator: &str) -> Option<PathBuf> {
        self.library.resolve_path_with(locator, |p| io.is_file(p))
    }
    pub(crate) fn sample_label(&self, path: &Path) -> Option<String> {
        self.library.catalog_label_for(path)
    }
    pub(crate) fn folder_samples(
        &self,
        io: &dyn HostIo,
        folder: &str,
    ) -> Result<Vec<(String, PathBuf)>> {
        self.library.list_folder_samples_with(
            folder,
            |p| io.is_dir(p),
            |p| io.canonicalize(p).unwrap_or_else(|_| p.to_path_buf()),
            |dir| {
                Ok(io
                    .read_dir(dir)?
                    .into_iter()
                    .map(|e| (e.path, !e.is_dir))
                    .collect())
            },
        )
    }

    pub(crate) fn load_folder_sample(
        &mut self,
        io: &dyn HostIo,
        path: &Path,
        locator: &str,
    ) -> Result<Arc<SampleData>> {
        self.load_sample(io, locator, false).or_else(|_| {
            let loaded = io.load_sample_file(path, Some(locator.to_string()))?;
            let canon = io.canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            self.library
                .cache_prepared_canonical(canon, Arc::clone(&loaded));
            Ok(loaded)
        })
    }
}
