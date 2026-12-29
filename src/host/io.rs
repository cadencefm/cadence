//! Production [`HostIo`] implementation connecting OS storage (`cadence-core::store`)
//! and edge persistence / external song codecs (`cadence-formats`) into `cadence-app`
//! while keeping `cadence-app` strictly free of OS filesystem defaults and `cadence-formats`.

use anyhow::{Context, Result};
use cadence_app::{DirEntryInfo, FileMetadataSummary, HostIo, ImportFormatSpec, ImportedProject};
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::{
    FilterEnvPreset, FilterGrooveCatalog, MAX_FILTER_GROOVES_BYTES,
};
use cadence_core::material::Project;
use cadence_core::midi_map::{MidiProfile, MidiProfileCatalog, MAX_MIDI_PROFILE_BYTES};
use cadence_core::mixer::LiveFlags;
use cadence_core::presets::{PresetCatalog, RackPreset, MAX_PRESET_BYTES};
use cadence_core::rack::ModuleSampleKey;
use cadence_core::sampler::{SampleData, SampleLibrary};
use cadence_core::store::{self, BundleFolder, BundleReport, Destination, MAX_PROJECT_BYTES};
use cadence_core::take::{Take, TakeJournalSink, MAX_TAKE_BYTES};
use cadence_formats::preview::peek_json_summary;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_PREVIEW_BYTES: u64 = 8 * 1024 * 1024;

enum StorageBackend {
    Os { settings: PathBuf },
    Virtual(Arc<dyn HostIo>),
}

/// Edge [`HostIo`] implementation combining OS or virtual byte storage with all
/// `cadence-formats` JSON/JSONL persistence and external song import codecs.
pub struct FormatsHostIo {
    backend: StorageBackend,
}

impl FormatsHostIo {
    /// Wrap a virtual [`HostIo`] (e.g. `MemoryHostIo`) so all structured persistence
    /// encodes and decodes real `cadence-formats` JSON/JSONL payloads through it.
    pub fn new(inner: Arc<dyn HostIo>) -> Self {
        Self {
            backend: StorageBackend::Virtual(inner),
        }
    }

    pub fn wrap(inner: Arc<dyn HostIo>) -> Arc<dyn HostIo> {
        Arc::new(Self::new(inner))
    }

    /// OS-backed [`HostIo`] with all `cadence-formats` persistence and import codecs. Settings are
    /// saved to `settings`, and controllers beside it, so only the program itself names the
    /// musician's own.
    pub fn os(settings: PathBuf) -> Arc<dyn HostIo> {
        Arc::new(Self {
            backend: StorageBackend::Os { settings },
        })
    }
}

impl HostIo for FormatsHostIo {
    fn bundled_examples_dir(&self) -> Option<PathBuf> {
        match &self.backend {
            StorageBackend::Os { .. } => {
                cadence_formats::resources::bundled_root().map(|root| root.join("examples"))
            }
            StorageBackend::Virtual(inner) => inner.bundled_examples_dir(),
        }
    }

    fn current_dir(&self) -> Result<PathBuf> {
        match &self.backend {
            StorageBackend::Os { .. } => store::current_dir(),
            StorageBackend::Virtual(inner) => inner.current_dir(),
        }
    }

    fn home_dir(&self) -> Option<PathBuf> {
        match &self.backend {
            StorageBackend::Os { .. } => store::home_dir(),
            StorageBackend::Virtual(inner) => inner.home_dir(),
        }
    }

    fn exists(&self, path: &Path) -> bool {
        match &self.backend {
            StorageBackend::Os { .. } => store::path_exists(path),
            StorageBackend::Virtual(inner) => inner.exists(path),
        }
    }

    fn is_dir(&self, path: &Path) -> bool {
        match &self.backend {
            StorageBackend::Os { .. } => store::is_dir(path),
            StorageBackend::Virtual(inner) => inner.is_dir(path),
        }
    }

    fn is_file(&self, path: &Path) -> bool {
        match &self.backend {
            StorageBackend::Os { .. } => store::is_file(path),
            StorageBackend::Virtual(inner) => inner.is_file(path),
        }
    }

    fn file_len(&self, path: &Path) -> Result<u64> {
        match &self.backend {
            StorageBackend::Os { .. } => store::file_len(path),
            StorageBackend::Virtual(inner) => inner.file_len(path),
        }
    }

    fn canonicalize(&self, path: &Path) -> Result<PathBuf> {
        match &self.backend {
            StorageBackend::Os { .. } => store::canonicalize(path),
            StorageBackend::Virtual(inner) => inner.canonicalize(path),
        }
    }

    fn read_dir(&self, path: &Path) -> Result<Vec<DirEntryInfo>> {
        match &self.backend {
            StorageBackend::Os { .. } => store::read_dir_entries(path),
            StorageBackend::Virtual(inner) => inner.read_dir(path),
        }
    }

    fn read_bounded(&self, path: &Path, max_bytes: u64) -> Result<Vec<u8>> {
        match &self.backend {
            StorageBackend::Os { .. } => store::read_bounded(path, max_bytes),
            StorageBackend::Virtual(inner) => inner.read_bounded(path, max_bytes),
        }
    }

    fn write_atomic(&self, to: &Destination, max_bytes: u64, payload: &[u8]) -> Result<()> {
        match &self.backend {
            StorageBackend::Os { .. } => to.write(max_bytes, payload),
            StorageBackend::Virtual(inner) => inner.write_atomic(to, max_bytes, payload),
        }
    }

    fn create_dir_all(&self, path: &Path) -> Result<()> {
        match &self.backend {
            StorageBackend::Os { .. } => store::create_dir_all(path),
            StorageBackend::Virtual(inner) => inner.create_dir_all(path),
        }
    }

    fn remove_file(&self, path: &Path) -> Result<()> {
        match &self.backend {
            StorageBackend::Os { .. } => store::remove_file(path),
            StorageBackend::Virtual(inner) => inner.remove_file(path),
        }
    }

    fn config_path(&self) -> PathBuf {
        match &self.backend {
            StorageBackend::Os { settings } => settings.clone(),
            StorageBackend::Virtual(inner) => inner.config_path(),
        }
    }

    fn save_user_config(&self, config: &UserConfig) -> Result<PathBuf> {
        match &self.backend {
            StorageBackend::Os { settings } => {
                cadence_formats::config::save_user_config_to(settings, config)?;
                Ok(settings.clone())
            }
            StorageBackend::Virtual(inner) => {
                let bytes = cadence_formats::config::write_user_config_json(config)?;
                let path = inner.save_user_config(config)?;
                let own = Destination::replacing(&path);
                inner.write_atomic(&own, cadence_formats::config::MAX_CONFIG_BYTES, &bytes)?;
                Ok(path)
            }
        }
    }

    fn load_document(&self, path: &Path) -> Result<(Project, LiveFlags)> {
        let bytes = self.read_bounded(path, MAX_PROJECT_BYTES)?;
        cadence_formats::project::parse_document_json(&bytes)
    }

    fn save_document(&self, to: &Destination, project: &Project, flags: &LiveFlags) -> Result<()> {
        project.validate()?;
        let mut payload = Vec::new();
        cadence_formats::project::write_document_json(&mut payload, project, flags)?;
        self.write_atomic(to, MAX_PROJECT_BYTES, &payload)
    }

    fn load_preset(&self, path: &Path) -> Result<RackPreset> {
        let bytes = self.read_bounded(path, MAX_PRESET_BYTES)?;
        cadence_formats::presets::parse_preset_json(&bytes)
    }

    fn save_preset(&self, to: &Destination, preset: &RackPreset) -> Result<()> {
        let bytes = cadence_formats::presets::write_preset_json(preset)?;
        self.write_atomic(to, MAX_PRESET_BYTES, &bytes)
    }

    fn discover_presets(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> PresetCatalog {
        match &self.backend {
            StorageBackend::Os { .. } => {
                cadence_formats::presets::discover_presets(extra_dirs, project_path, config)
            }
            StorageBackend::Virtual(inner) => {
                inner.discover_presets(extra_dirs, project_path, config)
            }
        }
    }

    fn discover_samples(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> SampleLibrary {
        match &self.backend {
            StorageBackend::Os { .. } => cadence_formats::samples::discover_samples_with_config(
                extra_dirs,
                project_path,
                config,
            ),
            StorageBackend::Virtual(inner) => {
                inner.discover_samples(extra_dirs, project_path, config)
            }
        }
    }

    fn load_filter_grooves(&self, roots: &[PathBuf]) -> FilterGrooveCatalog {
        match &self.backend {
            StorageBackend::Os { .. } => {
                cadence_formats::filter_grooves::load_filter_grooves_from_roots(roots)
            }
            StorageBackend::Virtual(inner) => {
                for root in roots {
                    let candidate = root.join("filter_grooves.json");
                    if let Ok(bytes) = inner.read_bounded(&candidate, MAX_FILTER_GROOVES_BYTES) {
                        if let Ok(cat) =
                            cadence_formats::filter_grooves::parse_filter_grooves_json(&bytes)
                        {
                            return cat.with_source_path(candidate);
                        }
                    }
                }
                inner.load_filter_grooves(roots)
            }
        }
    }

    fn load_filter_grooves_file(&self, path: &Path) -> Result<FilterGrooveCatalog> {
        let bytes = self
            .read_bounded(path, MAX_FILTER_GROOVES_BYTES)
            .with_context(|| format!("Reading Filter Groove Bank {}", path.display()))?;
        let catalog = cadence_formats::filter_grooves::parse_filter_grooves_json(&bytes)
            .with_context(|| format!("Parsing Filter Groove Bank {}", path.display()))?;
        Ok(catalog.with_source_path(path.to_path_buf()))
    }

    fn save_filter_grooves_file(
        &self,
        path: &Path,
        grooves: &[FilterEnvPreset],
    ) -> Result<FilterGrooveCatalog> {
        let catalog = FilterGrooveCatalog::from_grooves(grooves.to_vec())?;
        let bytes = cadence_formats::filter_grooves::write_filter_grooves_json(catalog.grooves())?;
        // The grooves already in the bank are among the ones being written.
        self.write_atomic(
            &Destination::replacing(path),
            MAX_FILTER_GROOVES_BYTES,
            &bytes,
        )?;
        Ok(catalog.with_source_path(path.to_path_buf()))
    }

    fn discover_midi_profiles(&self) -> MidiProfileCatalog {
        match &self.backend {
            StorageBackend::Os { settings } => {
                cadence_formats::midi_profile::discover_midi_profiles(settings)
            }
            StorageBackend::Virtual(inner) => inner.discover_midi_profiles(),
        }
    }

    fn load_midi_profile(&self, path: &Path) -> Result<MidiProfile> {
        let bytes = self
            .read_bounded(path, MAX_MIDI_PROFILE_BYTES)
            .with_context(|| format!("Reading MIDI profile {}", path.display()))?;
        cadence_formats::midi_profile::parse_midi_profile_json(path, &bytes)
    }

    fn save_midi_profile(&self, to: &Destination, profile: &MidiProfile) -> Result<()> {
        let bytes = cadence_formats::midi_profile::write_midi_profile_json(profile)?;
        self.write_atomic(to, MAX_MIDI_PROFILE_BYTES, &bytes)
    }

    fn save_portable_bundle(
        &self,
        project: &Project,
        flags: &LiveFlags,
        asset_base: &Path,
        library: &SampleLibrary,
        resolved: &HashMap<ModuleSampleKey, PathBuf>,
        folder: &Destination,
    ) -> Result<BundleReport> {
        match &self.backend {
            StorageBackend::Os { .. } => cadence_formats::bundle::save_portable_bundle(
                project, flags, asset_base, library, resolved, folder,
            ),
            StorageBackend::Virtual(inner) => {
                project.validate()?;
                let mut buf = Vec::new();
                cadence_formats::project::write_document_json(&mut buf, project, flags)?;
                let BundleFolder {
                    project: project_path,
                    samples: samples_dir,
                } = BundleFolder::at(&inner.canonicalize(folder.path())?);
                let song = folder.with_path(&project_path);
                inner.write_atomic(&song, MAX_PROJECT_BYTES, &buf)?;
                inner.create_dir_all(&samples_dir)?;
                Ok(BundleReport {
                    project_path,
                    samples_dir,
                    samples_copied: 0,
                    missing_samples: Vec::new(),
                })
            }
        }
    }

    fn next_session_take_path(&self, takes_dir: &Path) -> Result<PathBuf> {
        match &self.backend {
            StorageBackend::Os { .. } => store::next_session_take_path(takes_dir),
            StorageBackend::Virtual(inner) => inner.next_session_take_path(takes_dir),
        }
    }

    fn open_take_sink(&self, path: &Path) -> Result<Box<dyn TakeJournalSink>> {
        match &self.backend {
            StorageBackend::Os { .. } => {
                cadence_formats::take::open_disk_journal_sink(path.to_path_buf())
            }
            StorageBackend::Virtual(inner) => {
                // The journal took this name for itself when the take began.
                let target = Destination::replacing(path);
                let io = Arc::clone(inner);
                Ok(Box::new(
                    cadence_formats::take::MemoryJsonlSink::with_on_seal(move |bytes| {
                        io.write_atomic(&target, MAX_TAKE_BYTES, &bytes)
                    }),
                ))
            }
        }
    }

    fn load_take(&self, path: &Path, recover: bool) -> Result<Take> {
        let bytes = self
            .read_bounded(path, MAX_TAKE_BYTES)
            .with_context(|| format!("Reading take {}", path.display()))?;
        cadence_formats::take::parse_take_jsonl(&bytes, recover)
            .with_context(|| format!("Parsing take {}", path.display()))
    }

    fn save_take(&self, to: &Destination, take: &Take) -> Result<()> {
        let bytes = cadence_formats::take::write_take_jsonl(take)?;
        self.write_atomic(to, MAX_TAKE_BYTES, &bytes)
    }

    fn prune_takes_dir(&self, takes_dir: &Path, max_keep: usize) -> Result<usize> {
        match &self.backend {
            StorageBackend::Os { .. } => store::prune_takes_dir(takes_dir, max_keep),
            StorageBackend::Virtual(inner) => inner.prune_takes_dir(takes_dir, max_keep),
        }
    }

    fn load_sample_file(&self, path: &Path, label: Option<String>) -> Result<Arc<SampleData>> {
        match &self.backend {
            StorageBackend::Os { .. } => cadence_core::sampler::load_sample_file(path, label),
            StorageBackend::Virtual(inner) => inner.load_sample_file(path, label),
        }
    }

    fn peek_file_summary(&self, path: &Path) -> Option<FileMetadataSummary> {
        if let Ok(len) = self.file_len(path) {
            if len > MAX_PREVIEW_BYTES {
                return Some(FileMetadataSummary::TooLarge { bytes: len });
            }
        }
        let Ok(bytes) = self.read_bounded(path, MAX_PREVIEW_BYTES) else {
            return None;
        };
        Some(peek_json_summary(&bytes))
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
