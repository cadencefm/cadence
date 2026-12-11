//! Production [`HostIo`] bridge connecting `cadence-formats` external song codecs
//! into `cadence-app` while keeping `cadence-app` strictly free of `cadence-formats`.
use anyhow::Result;
use cadence_app::{CoreHostIo, DirEntryInfo, HostIo, ImportFormatSpec, ImportedProject};
use cadence_core::bundle::BundleReport;
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::FilterGrooveCatalog;
use cadence_core::material::Project;
use cadence_core::mixer::LiveFlags;
use cadence_core::presets::PresetCatalog;
use cadence_core::rack::ModuleSampleKey;
use cadence_core::sampler::{SampleData, SampleLibrary};
use cadence_core::take::TakeJournalSink;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// [`HostIo`] decorator that delegates filesystem and asset operations to an inner
/// [`HostIo`] while bridging external song format discovery, header previews, and
/// decoding through `cadence-formats`.
pub struct FormatsHostIo {
    inner: Arc<dyn HostIo>,
}

impl FormatsHostIo {
    pub fn new(inner: Arc<dyn HostIo>) -> Self {
        Self { inner }
    }

    pub fn wrap(inner: Arc<dyn HostIo>) -> Arc<dyn HostIo> {
        Arc::new(Self::new(inner))
    }

    /// Standard OS-backed [`HostIo`] with enabled `cadence-formats` importers.
    pub fn default_os() -> Arc<dyn HostIo> {
        Self::wrap(Arc::new(CoreHostIo))
    }
}

impl HostIo for FormatsHostIo {
    fn current_dir(&self) -> Result<PathBuf> {
        self.inner.current_dir()
    }

    fn home_dir(&self) -> Option<PathBuf> {
        self.inner.home_dir()
    }

    fn exists(&self, path: &Path) -> bool {
        self.inner.exists(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.inner.is_dir(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.inner.is_file(path)
    }

    fn file_len(&self, path: &Path) -> Result<u64> {
        self.inner.file_len(path)
    }

    fn canonicalize(&self, path: &Path) -> Result<PathBuf> {
        self.inner.canonicalize(path)
    }

    fn read_dir(&self, path: &Path) -> Result<Vec<DirEntryInfo>> {
        self.inner.read_dir(path)
    }

    fn read_bounded(&self, path: &Path, max_bytes: u64) -> Result<Vec<u8>> {
        self.inner.read_bounded(path, max_bytes)
    }

    fn write_atomic(&self, path: &Path, max_bytes: u64, payload: &[u8]) -> Result<()> {
        self.inner.write_atomic(path, max_bytes, payload)
    }

    fn create_dir_all(&self, path: &Path) -> Result<()> {
        self.inner.create_dir_all(path)
    }

    fn remove_file(&self, path: &Path) -> Result<()> {
        self.inner.remove_file(path)
    }

    fn config_path(&self) -> PathBuf {
        self.inner.config_path()
    }

    fn save_user_config(&self, config: &UserConfig) -> Result<PathBuf> {
        self.inner.save_user_config(config)
    }

    fn discover_presets(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> PresetCatalog {
        self.inner
            .discover_presets(extra_dirs, project_path, config)
    }

    fn discover_samples(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> SampleLibrary {
        self.inner
            .discover_samples(extra_dirs, project_path, config)
    }

    fn load_filter_grooves(&self, roots: &[PathBuf]) -> FilterGrooveCatalog {
        self.inner.load_filter_grooves(roots)
    }

    fn save_portable_bundle(
        &self,
        project: &Project,
        flags: &LiveFlags,
        asset_base: &Path,
        library: &SampleLibrary,
        resolved: &HashMap<ModuleSampleKey, PathBuf>,
        target_dir: &Path,
    ) -> Result<BundleReport> {
        self.inner
            .save_portable_bundle(project, flags, asset_base, library, resolved, target_dir)
    }

    fn next_session_take_path(&self, takes_dir: &Path) -> Result<PathBuf> {
        self.inner.next_session_take_path(takes_dir)
    }

    fn open_take_sink(&self, path: &Path) -> Result<Box<dyn TakeJournalSink>> {
        self.inner.open_take_sink(path)
    }

    fn prune_takes_dir(&self, takes_dir: &Path, max_keep: usize) -> Result<usize> {
        self.inner.prune_takes_dir(takes_dir, max_keep)
    }

    fn load_sample_file(&self, path: &Path, label: Option<String>) -> Result<Arc<SampleData>> {
        self.inner.load_sample_file(path, label)
    }

    fn supported_import_formats(&self) -> Vec<ImportFormatSpec> {
        cadence_formats::supported_import_formats()
            .iter()
            .map(|spec| ImportFormatSpec {
                id: spec.id,
                label: spec.label,
                badge: spec.badge,
                extensions: spec.extensions,
                max_bytes: spec.max_bytes,
            })
            .collect()
    }

    fn is_known_import_path(&self, path: &Path) -> bool {
        cadence_formats::is_known_import_path(path)
    }

    fn peek_import_header_bytes(
        &self,
        ext: &str,
        bytes: &[u8],
        fallback_title: &str,
    ) -> Result<String> {
        cadence_formats::peek_import_header_bytes(ext, bytes, fallback_title)
    }

    fn import_bytes_with_presets(
        &self,
        ext: &str,
        bytes: &[u8],
        fallback_title: &str,
        catalog: &PresetCatalog,
    ) -> Result<ImportedProject> {
        let imported =
            cadence_formats::import_bytes_with_presets(ext, bytes, fallback_title, catalog)?;
        Ok(ImportedProject {
            format_id: imported.format_id,
            project: imported.project,
            status_line: imported.status_line,
            notices: imported.notices,
        })
    }
}
