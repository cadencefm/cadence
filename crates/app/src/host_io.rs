//! Narrow host I/O abstraction owned by `cadence-app`.
//!
//! All filesystem, environment, document, preset, groove bank, MIDI profile,
//! config, take, bundle, and sample-file I/O inside `cadence-app` routes
//! through [`HostIo`] via typed domain snapshots, keeping the controller free
//! of direct OS filesystem calls and on-disk serialization codecs, and 100%
//! testable in memory via [`MemoryHostIo`].

use anyhow::{bail, ensure, Context, Result};
use cadence_core::assets::PortableBundle;
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::{FilterEnvPreset, FilterGrooveCatalog};
use cadence_core::material::Project;
use cadence_core::midi_map::MidiProfile;
use cadence_core::mixer::LiveFlags;
use cadence_core::presets::{PresetCatalog, RackPreset};
use cadence_core::sampler::{SampleData, SampleLibrary};
use cadence_core::store::BundleReport;
use cadence_core::store::WriteMode;
use cadence_core::take::{MemoryJournalSink, Take, TakeJournalSink};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, RwLock};

pub use cadence_core::store::{DirEntryInfo, FileMetadataSummary};

/// Static metadata describing an enabled external song import format exposed by [`HostIo`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportFormatSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub badge: &'static str,
    pub extensions: &'static [&'static str],
    pub max_bytes: u64,
}

/// Result of importing an external song format into a validated Cadence [`Project`].
#[derive(Clone, Debug)]
pub struct ImportedProject {
    pub format_id: &'static str,
    pub project: Project,
    pub status_line: String,
    pub notices: Vec<String>,
}

/// Look up an enabled external import format by file extension (case-insensitive, without leading dot).
pub fn find_import_format_by_ext(io: &dyn HostIo, ext: &str) -> Option<ImportFormatSpec> {
    let trimmed = ext.trim_start_matches('.');
    io.supported_import_formats().into_iter().find(|spec| {
        spec.extensions
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(trimmed))
    })
}

/// Look up an enabled external import format for `path` from its file extension.
pub fn find_import_format_for_path(io: &dyn HostIo, path: &Path) -> Option<ImportFormatSpec> {
    path.extension()
        .and_then(|e| e.to_str())
        .and_then(|ext| find_import_format_by_ext(io, ext))
}

pub(crate) struct SampleFolders<'a>(pub &'a dyn HostIo);

impl cadence_core::sampler::SampleFolders for SampleFolders<'_> {
    fn canonical(&self, path: &Path) -> PathBuf {
        self.0
            .canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf())
    }
    fn is_dir(&self, path: &Path) -> bool {
        self.0.is_dir(path)
    }
    fn children(&self, dir: &Path) -> Result<Vec<(PathBuf, bool)>> {
        Ok(self
            .0
            .read_dir(dir)?
            .into_iter()
            .map(|entry| (entry.path, entry.is_dir))
            .collect())
    }
}

/// Narrow host I/O trait injected into [`crate::App`].
pub trait HostIo: Send + Sync {
    fn current_dir(&self) -> Result<PathBuf>;
    /// Installed data root, independent of the open document and launch directory.
    fn bundled_root(&self) -> Option<PathBuf> {
        None
    }
    fn home_dir(&self) -> Option<PathBuf>;
    fn exists(&self, path: &Path) -> bool;
    fn is_dir(&self, path: &Path) -> bool;
    fn is_file(&self, path: &Path) -> bool;
    fn file_len(&self, path: &Path) -> Result<u64>;
    fn canonicalize(&self, path: &Path) -> Result<PathBuf>;
    fn read_dir(&self, path: &Path) -> Result<Vec<DirEntryInfo>>;
    fn read_bounded(&self, path: &Path, max_bytes: u64) -> Result<Vec<u8>>;
    fn write_atomic(
        &self,
        path: &Path,
        max_bytes: u64,
        payload: &[u8],
        mode: WriteMode,
    ) -> Result<()>;
    fn create_dir_all(&self, path: &Path) -> Result<()>;
    /// A journal can be removed only while the host still owns the original file.
    fn discard_take_journal(&self, path: &Path) -> Result<()>;

    fn config_path(&self) -> PathBuf;
    fn save_user_config(&self, config: &UserConfig) -> Result<PathBuf>;

    fn load_document(&self, path: &Path) -> Result<(Project, LiveFlags)>;
    fn save_document(
        &self,
        path: &Path,
        project: &Project,
        flags: &LiveFlags,
        mode: WriteMode,
    ) -> Result<()>;

    fn load_preset(&self, path: &Path) -> Result<RackPreset>;
    fn save_preset(&self, path: &Path, preset: &RackPreset, mode: WriteMode) -> Result<()>;
    fn discover_presets(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> PresetCatalog;

    fn discover_samples(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> SampleLibrary;

    fn load_filter_grooves(&self, roots: &[PathBuf]) -> FilterGrooveCatalog;
    fn load_filter_grooves_file(&self, path: &Path) -> Result<FilterGrooveCatalog>;
    fn save_filter_grooves_file(
        &self,
        path: &Path,
        grooves: &[FilterEnvPreset],
        mode: WriteMode,
    ) -> Result<FilterGrooveCatalog>;

    fn load_midi_profile(&self, path: &Path) -> Result<MidiProfile>;
    fn save_midi_profile(&self, path: &Path, profile: &MidiProfile, mode: WriteMode) -> Result<()>;

    fn save_portable_bundle(
        &self,
        bundle: &PortableBundle,
        target_dir: &Path,
    ) -> Result<BundleReport>;

    fn create_take_sink(&self, takes_dir: &Path) -> Result<(PathBuf, Box<dyn TakeJournalSink>)>;
    fn load_take(&self, path: &Path, recover: bool) -> Result<Take>;
    fn save_take(&self, path: &Path, take: &Take, mode: WriteMode) -> Result<()>;
    fn prune_take_journals(&self, latest: &Path, max_keep: usize) -> Result<usize>;

    fn load_sample_file(&self, path: &Path, label: Option<String>) -> Result<Arc<SampleData>>;

    /// Summarize a persisted JSON file for File Hub previews without exposing raw JSON to `cadence-app`.
    fn peek_file_summary(&self, _path: &Path) -> Option<FileMetadataSummary> {
        None
    }

    /// External song import formats enabled by the host shell.
    fn supported_import_formats(&self) -> Vec<ImportFormatSpec> {
        Vec::new()
    }

    /// True if `path` has a file extension belonging to a known external song format
    /// (even if its feature is disabled in this build).
    fn is_known_import_path(&self, _path: &Path) -> bool {
        false
    }

    /// Format a concise human-readable header preview line for an external format payload.
    fn peek_import_header_bytes(
        &self,
        ext: &str,
        _bytes: &[u8],
        _fallback_title: &str,
    ) -> Result<String> {
        let ext_lower = ext.trim_start_matches('.').to_ascii_lowercase();
        bail!("Unsupported import format '.{ext_lower}'")
    }

    /// Import an in-memory external song payload into a validated Cadence [`Project`].
    fn import_bytes_with_presets(
        &self,
        ext: &str,
        _bytes: &[u8],
        _fallback_title: &str,
        _catalog: &PresetCatalog,
    ) -> Result<ImportedProject> {
        let ext_lower = ext.trim_start_matches('.').to_ascii_lowercase();
        bail!("Unsupported import format '.{ext_lower}'")
    }
}

impl dyn HostIo + '_ {
    pub(crate) fn check_generated_output(&self, path: &Path, project: Option<&Path>) -> Result<()> {
        ensure!(
            self.resolve_output_path(path, project)? == path,
            "Generated audio path is redirected: {}",
            path.display()
        );
        Ok(())
    }

    /// Canonical output for a single file or directory. Retain the requested leaf
    /// and reject paths which would overwrite resources owned by the session.
    pub(crate) fn resolve_output_path(
        &self,
        requested: &Path,
        project: Option<&Path>,
    ) -> Result<PathBuf> {
        let name = requested.file_name().context("Choose an output filename")?;
        let parent = crate::absolute_parent_with_io(self, requested)?;
        // A pending parent can contain ".." that exposes a second existing alias.
        let target = canonical_or_pending(self, &parent).join(name);
        if self.exists(&target) {
            ensure!(
                self.canonicalize(&target)? == target,
                "Choose an output without redirection: {}",
                target.display()
            );
        }
        let resolved = |path: &Path| -> Result<PathBuf> {
            let path = if path.is_absolute() {
                path.to_owned()
            } else {
                self.current_dir()?.join(path)
            };
            Ok(canonical_or_pending(self, &path))
        };
        if let Some(root) = self.bundled_presets_dir() {
            ensure!(
                !target.starts_with(resolved(&root)?),
                "Bundled presets are read-only. Choose a different output directory."
            );
        }
        ensure!(
            target != resolved(&self.config_path())?,
            "Cannot replace the settings file with an output"
        );
        if let Some(project) = project {
            ensure!(
                target != resolved(project)?,
                "Cannot replace the open project with an output"
            );
        }
        Ok(target)
    }

    /// Keep known but disabled formats on the import path for their diagnostic.
    pub(crate) fn is_external_song(&self, path: &Path) -> bool {
        self.is_known_import_path(path) || find_import_format_for_path(self, path).is_some()
    }

    pub(crate) fn bundled_examples_dir(&self) -> Option<PathBuf> {
        self.bundled_root().map(|root| root.join("examples"))
    }

    pub(crate) fn bundled_presets_dir(&self) -> Option<PathBuf> {
        self.bundled_root().map(|root| root.join("presets"))
    }
}

impl<T: HostIo + ?Sized> HostIo for Arc<T> {
    fn current_dir(&self) -> Result<PathBuf> {
        (**self).current_dir()
    }
    fn bundled_root(&self) -> Option<PathBuf> {
        (**self).bundled_root()
    }
    fn home_dir(&self) -> Option<PathBuf> {
        (**self).home_dir()
    }
    fn exists(&self, path: &Path) -> bool {
        (**self).exists(path)
    }
    fn is_dir(&self, path: &Path) -> bool {
        (**self).is_dir(path)
    }
    fn is_file(&self, path: &Path) -> bool {
        (**self).is_file(path)
    }
    fn file_len(&self, path: &Path) -> Result<u64> {
        (**self).file_len(path)
    }
    fn canonicalize(&self, path: &Path) -> Result<PathBuf> {
        (**self).canonicalize(path)
    }
    fn read_dir(&self, path: &Path) -> Result<Vec<DirEntryInfo>> {
        (**self).read_dir(path)
    }
    fn read_bounded(&self, path: &Path, max_bytes: u64) -> Result<Vec<u8>> {
        (**self).read_bounded(path, max_bytes)
    }
    fn write_atomic(
        &self,
        path: &Path,
        max_bytes: u64,
        payload: &[u8],
        mode: WriteMode,
    ) -> Result<()> {
        (**self).write_atomic(path, max_bytes, payload, mode)
    }
    fn create_dir_all(&self, path: &Path) -> Result<()> {
        (**self).create_dir_all(path)
    }
    fn discard_take_journal(&self, path: &Path) -> Result<()> {
        (**self).discard_take_journal(path)
    }
    fn config_path(&self) -> PathBuf {
        (**self).config_path()
    }
    fn save_user_config(&self, config: &UserConfig) -> Result<PathBuf> {
        (**self).save_user_config(config)
    }
    fn load_document(&self, path: &Path) -> Result<(Project, LiveFlags)> {
        (**self).load_document(path)
    }
    fn save_document(
        &self,
        path: &Path,
        project: &Project,
        flags: &LiveFlags,
        mode: WriteMode,
    ) -> Result<()> {
        (**self).save_document(path, project, flags, mode)
    }
    fn load_preset(&self, path: &Path) -> Result<RackPreset> {
        (**self).load_preset(path)
    }
    fn save_preset(&self, path: &Path, preset: &RackPreset, mode: WriteMode) -> Result<()> {
        (**self).save_preset(path, preset, mode)
    }
    fn discover_presets(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> PresetCatalog {
        (**self).discover_presets(extra_dirs, project_path, config)
    }
    fn discover_samples(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> SampleLibrary {
        (**self).discover_samples(extra_dirs, project_path, config)
    }
    fn load_filter_grooves(&self, roots: &[PathBuf]) -> FilterGrooveCatalog {
        (**self).load_filter_grooves(roots)
    }
    fn load_filter_grooves_file(&self, path: &Path) -> Result<FilterGrooveCatalog> {
        (**self).load_filter_grooves_file(path)
    }
    fn save_filter_grooves_file(
        &self,
        path: &Path,
        grooves: &[FilterEnvPreset],
        mode: WriteMode,
    ) -> Result<FilterGrooveCatalog> {
        (**self).save_filter_grooves_file(path, grooves, mode)
    }
    fn load_midi_profile(&self, path: &Path) -> Result<MidiProfile> {
        (**self).load_midi_profile(path)
    }
    fn save_midi_profile(&self, path: &Path, profile: &MidiProfile, mode: WriteMode) -> Result<()> {
        (**self).save_midi_profile(path, profile, mode)
    }
    fn save_portable_bundle(
        &self,
        bundle: &PortableBundle,
        target_dir: &Path,
    ) -> Result<BundleReport> {
        (**self).save_portable_bundle(bundle, target_dir)
    }
    fn create_take_sink(&self, takes_dir: &Path) -> Result<(PathBuf, Box<dyn TakeJournalSink>)> {
        (**self).create_take_sink(takes_dir)
    }
    fn load_take(&self, path: &Path, recover: bool) -> Result<Take> {
        (**self).load_take(path, recover)
    }
    fn save_take(&self, path: &Path, take: &Take, mode: WriteMode) -> Result<()> {
        (**self).save_take(path, take, mode)
    }
    fn prune_take_journals(&self, latest: &Path, max_keep: usize) -> Result<usize> {
        (**self).prune_take_journals(latest, max_keep)
    }
    fn load_sample_file(&self, path: &Path, label: Option<String>) -> Result<Arc<SampleData>> {
        (**self).load_sample_file(path, label)
    }
    fn peek_file_summary(&self, path: &Path) -> Option<FileMetadataSummary> {
        (**self).peek_file_summary(path)
    }
    fn supported_import_formats(&self) -> Vec<ImportFormatSpec> {
        (**self).supported_import_formats()
    }
    fn is_known_import_path(&self, path: &Path) -> bool {
        (**self).is_known_import_path(path)
    }
    fn peek_import_header_bytes(
        &self,
        ext: &str,
        bytes: &[u8],
        fallback_title: &str,
    ) -> Result<String> {
        (**self).peek_import_header_bytes(ext, bytes, fallback_title)
    }
    fn import_bytes_with_presets(
        &self,
        ext: &str,
        bytes: &[u8],
        fallback_title: &str,
        catalog: &PresetCatalog,
    ) -> Result<ImportedProject> {
        (**self).import_bytes_with_presets(ext, bytes, fallback_title, catalog)
    }
}

#[derive(Default)]
struct MemoryFs {
    cwd: PathBuf,
    bundled_root: Option<PathBuf>,
    home_dir: Option<PathBuf>,
    dirs: BTreeSet<PathBuf>,
    files: BTreeMap<PathBuf, Vec<u8>>,
    documents: BTreeMap<PathBuf, (Project, LiveFlags)>,
    presets_by_path: BTreeMap<PathBuf, RackPreset>,
    midi_profiles: BTreeMap<PathBuf, MidiProfile>,
    filter_grooves_by_path: BTreeMap<PathBuf, FilterGrooveCatalog>,
    takes: BTreeMap<PathBuf, Take>,
    journals: BTreeSet<PathBuf>,
    samples: HashMap<PathBuf, Arc<SampleData>>,
    saved_config: Option<UserConfig>,
    presets: PresetCatalog,
    filter_grooves: FilterGrooveCatalog,
    take_seq: u64,
}

impl MemoryFs {
    fn has_file(&self, norm: &Path) -> bool {
        self.files.contains_key(norm)
            || self.documents.contains_key(norm)
            || self.presets_by_path.contains_key(norm)
            || self.midi_profiles.contains_key(norm)
            || self.filter_grooves_by_path.contains_key(norm)
            || self.takes.contains_key(norm)
    }

    fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.files
            .keys()
            .chain(self.documents.keys())
            .chain(self.presets_by_path.keys())
            .chain(self.midi_profiles.keys())
            .chain(self.filter_grooves_by_path.keys())
            .chain(self.takes.keys())
    }

    fn all_file_paths(&self) -> BTreeSet<PathBuf> {
        self.paths().cloned().collect()
    }

    fn empty_destination(&self, dir: &Path) -> bool {
        !dir.ancestors().any(|path| self.has_file(path))
            && (!self.dirs.contains(dir)
                || (!self
                    .dirs
                    .iter()
                    .any(|path| path != dir && path.starts_with(dir))
                    && !self.paths().any(|path| path.starts_with(dir))))
    }

    fn remove_all_at(&mut self, norm: &Path) {
        self.files.remove(norm);
        self.documents.remove(norm);
        self.presets_by_path.remove(norm);
        self.midi_profiles.remove(norm);
        self.filter_grooves_by_path.remove(norm);
        self.takes.remove(norm);
        self.journals.remove(norm);
        self.samples.remove(norm);
    }

    fn prepare_write(&mut self, norm: &Path, mode: WriteMode) -> Result<()> {
        ensure!(
            !self.dirs.contains(norm),
            "{} is a directory",
            norm.display()
        );
        ensure!(
            mode == WriteMode::Replace || !self.has_file(norm),
            "{} already exists",
            norm.display()
        );
        ensure!(
            !norm.ancestors().skip(1).any(|parent| self.has_file(parent)),
            "Invalid parent for {}",
            norm.display()
        );
        self.ensure_parent_dirs(norm);
        self.remove_all_at(norm);
        Ok(())
    }

    fn ensure_parent_dirs(&mut self, norm: &Path) {
        if let Some(parent) = norm.parent() {
            insert_ancestors(&mut self.dirs, parent);
        }
    }
}

/// 100% pure in-memory [`HostIo`] implementation for deterministic, disk-free,
/// serialization-free controller tests.
pub struct MemoryHostIo {
    state: Arc<RwLock<MemoryFs>>,
}

impl Default for MemoryHostIo {
    fn default() -> Self {
        Self::new("/virtual")
    }
}

impl MemoryHostIo {
    /// The edge host supplies its serializer for the same prepared document.
    pub fn publish_encoded_bundle(
        &self,
        bundle: &PortableBundle,
        target: &Path,
        encode: impl FnOnce(&PortableBundle) -> Result<Vec<u8>>,
    ) -> Result<BundleReport> {
        self.publish_bundle(bundle, target, Some(encode(bundle)?))
    }

    /// Validate every source and claim the destination under the same lock.
    fn publish_bundle(
        &self,
        bundle: &PortableBundle,
        target: &Path,
        document: Option<Vec<u8>>,
    ) -> Result<BundleReport> {
        use cadence_core::store::MAX_PROJECT_BYTES;
        ensure!(
            target.file_name().is_some(),
            "Choose a new or empty folder for the bundle"
        );
        ensure!(
            document
                .as_ref()
                .is_none_or(|bytes| bytes.len() as u64 <= MAX_PROJECT_BYTES),
            "Bundled project exceeds {MAX_PROJECT_BYTES} bytes"
        );
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let dir = normalize_path(&fs.cwd, target);
        ensure!(
            fs.empty_destination(&dir),
            "Choose a new or empty folder for the bundle: {}",
            dir.display()
        );
        let report = bundle.report(&dir);
        let mut copies = Vec::with_capacity(bundle.files().len());
        for (source, name) in bundle.files() {
            let bytes = fs
                .files
                .get(source)
                .with_context(|| format!("Reading bundle source {}", source.display()))?;
            PortableBundle::validate_sample_size(bytes.len() as u64)
                .with_context(|| format!("Bundling sample {}", source.display()))?;
            copies.push((report.samples_dir.join(name), bytes.clone()));
        }
        insert_ancestors(&mut fs.dirs, &report.samples_dir);
        fs.files.extend(copies);
        match document {
            Some(bytes) => {
                fs.files.insert(report.project_path.clone(), bytes);
            }
            None => {
                fs.documents.insert(
                    report.project_path.clone(),
                    (bundle.project().clone(), bundle.flags().clone()),
                );
            }
        }
        Ok(report)
    }

    pub fn new(cwd: impl Into<PathBuf>) -> Self {
        let cwd = normalize_path(Path::new("/"), &cwd.into());
        let mut dirs = BTreeSet::new();
        insert_ancestors(&mut dirs, &cwd);
        Self {
            state: Arc::new(RwLock::new(MemoryFs {
                cwd,
                dirs,
                ..MemoryFs::default()
            })),
        }
    }

    pub fn set_bundled_root(&self, path: impl AsRef<Path>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        fs.bundled_root = Some(normalize_path(&fs.cwd, path.as_ref()));
    }

    pub fn insert_file(&self, path: impl AsRef<Path>, bytes: impl Into<Vec<u8>>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.ensure_parent_dirs(&norm);
        fs.remove_all_at(&norm);
        fs.files.insert(norm, bytes.into());
    }

    pub fn insert_document(&self, path: impl AsRef<Path>, project: Project, flags: LiveFlags) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.ensure_parent_dirs(&norm);
        fs.documents.insert(norm, (project, flags));
    }

    pub fn saved_document(&self, path: impl AsRef<Path>) -> Option<(Project, LiveFlags)> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.documents.get(&norm).cloned()
    }

    pub fn insert_preset(&self, path: impl AsRef<Path>, preset: RackPreset) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.ensure_parent_dirs(&norm);
        fs.presets_by_path.insert(norm, preset);
    }

    pub fn saved_preset(&self, path: impl AsRef<Path>) -> Option<RackPreset> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.presets_by_path.get(&norm).cloned()
    }

    pub fn insert_midi_profile(&self, path: impl AsRef<Path>, profile: MidiProfile) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.ensure_parent_dirs(&norm);
        fs.midi_profiles.insert(norm, profile);
    }

    pub fn saved_midi_profile(&self, path: impl AsRef<Path>) -> Option<MidiProfile> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.midi_profiles.get(&norm).cloned()
    }

    pub fn insert_filter_grooves_file(&self, path: impl AsRef<Path>, catalog: FilterGrooveCatalog) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.ensure_parent_dirs(&norm);
        fs.filter_grooves_by_path
            .insert(norm.clone(), catalog.with_source_path(norm));
    }

    pub fn saved_filter_grooves(&self, path: impl AsRef<Path>) -> Option<FilterGrooveCatalog> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.filter_grooves_by_path.get(&norm).cloned()
    }

    pub fn insert_take(&self, path: impl AsRef<Path>, take: Take) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.ensure_parent_dirs(&norm);
        fs.remove_all_at(&norm);
        fs.takes.insert(norm, take);
    }

    pub fn saved_take(&self, path: impl AsRef<Path>) -> Option<Take> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.takes.get(&norm).cloned()
    }

    pub fn create_dir(&self, path: impl AsRef<Path>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        insert_ancestors(&mut fs.dirs, &norm);
    }

    pub fn set_home_dir(&self, path: impl AsRef<Path>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        insert_ancestors(&mut fs.dirs, &norm);
        fs.home_dir = Some(norm);
    }

    pub fn read_file(&self, path: impl AsRef<Path>) -> Option<Vec<u8>> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.files.get(&norm).cloned()
    }

    pub fn file_paths(&self) -> Vec<PathBuf> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        fs.all_file_paths().into_iter().collect()
    }

    pub fn saved_config(&self) -> Option<UserConfig> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        fs.saved_config.clone()
    }

    pub fn set_presets(&self, presets: PresetCatalog) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        fs.presets = presets;
    }

    pub fn set_filter_grooves(&self, filter_grooves: FilterGrooveCatalog) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        fs.filter_grooves = filter_grooves;
    }

    pub fn insert_sample(&self, path: impl AsRef<Path>, sample: Arc<SampleData>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.ensure_parent_dirs(&norm);
        fs.files.entry(norm.clone()).or_default();
        fs.samples.insert(norm, sample);
    }
}

impl HostIo for MemoryHostIo {
    fn current_dir(&self) -> Result<PathBuf> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        Ok(fs.cwd.clone())
    }

    fn bundled_root(&self) -> Option<PathBuf> {
        self.state
            .read()
            .expect("MemoryHostIo lock")
            .bundled_root
            .clone()
    }

    fn home_dir(&self) -> Option<PathBuf> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        fs.home_dir.clone()
    }

    fn exists(&self, path: &Path) -> bool {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        fs.has_file(&norm) || fs.dirs.contains(&norm)
    }

    fn is_dir(&self, path: &Path) -> bool {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        fs.dirs.contains(&norm)
    }

    fn is_file(&self, path: &Path) -> bool {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        fs.has_file(&norm)
    }

    fn file_len(&self, path: &Path) -> Result<u64> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        if let Some(bytes) = fs.files.get(&norm) {
            return Ok(bytes.len() as u64);
        }
        ensure!(
            fs.has_file(&norm),
            "Missing virtual file {}",
            path.display()
        );
        Ok(1)
    }

    fn canonicalize(&self, path: &Path) -> Result<PathBuf> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        Ok(normalize_path(&fs.cwd, path))
    }

    fn read_dir(&self, path: &Path) -> Result<Vec<DirEntryInfo>> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let dir = normalize_path(&fs.cwd, path);
        ensure!(
            fs.dirs.contains(&dir),
            "Virtual directory does not exist: {}",
            path.display()
        );
        let mut entries = Vec::new();
        for d in &fs.dirs {
            if d.parent() == Some(dir.as_path()) && d != &dir {
                if let Some(name) = d.file_name().and_then(|n| n.to_str()) {
                    entries.push(DirEntryInfo {
                        path: d.clone(),
                        file_name: name.to_string(),
                        is_dir: true,
                        is_file: false,
                    });
                }
            }
        }
        for f in fs.all_file_paths() {
            if f.parent() == Some(dir.as_path()) {
                if let Some(file_name) = f.file_name().and_then(|n| n.to_str()).map(str::to_string)
                {
                    entries.push(DirEntryInfo {
                        path: f,
                        file_name,
                        is_dir: false,
                        is_file: true,
                    });
                }
            }
        }
        Ok(entries)
    }

    fn read_bounded(&self, path: &Path, max_bytes: u64) -> Result<Vec<u8>> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        let bytes = fs
            .files
            .get(&norm)
            .with_context(|| format!("Opening {}", path.display()))?;
        ensure!(
            bytes.len() as u64 <= max_bytes,
            "{} exceeds {max_bytes} byte limit",
            path.display()
        );
        Ok(bytes.clone())
    }

    fn write_atomic(
        &self,
        path: &Path,
        max_bytes: u64,
        payload: &[u8],
        mode: WriteMode,
    ) -> Result<()> {
        ensure!(
            payload.len() as u64 <= max_bytes,
            "Refusing to write {} ({} bytes exceeds {max_bytes} byte limit)",
            path.display(),
            payload.len()
        );
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        fs.prepare_write(&norm, mode)?;
        fs.files.insert(norm, payload.to_vec());
        Ok(())
    }

    fn create_dir_all(&self, path: &Path) -> Result<()> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        insert_ancestors(&mut fs.dirs, &norm);
        Ok(())
    }

    fn discard_take_journal(&self, path: &Path) -> Result<()> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        ensure!(
            fs.journals.remove(&norm),
            "Journal identity changed, preserved {}",
            norm.display()
        );
        fs.takes.remove(&norm);
        Ok(())
    }

    fn config_path(&self) -> PathBuf {
        let fs = self.state.read().expect("MemoryHostIo lock");
        fs.cwd.join("config.json")
    }

    fn save_user_config(&self, config: &UserConfig) -> Result<PathBuf> {
        config.validate()?;
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let path = fs.cwd.join("config.json");
        fs.saved_config = Some(config.clone());
        Ok(path)
    }

    fn load_document(&self, path: &Path) -> Result<(Project, LiveFlags)> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        let (project, flags) = fs
            .documents
            .get(&norm)
            .cloned()
            .with_context(|| format!("Opening {}", path.display()))?;
        project.validate()?;
        project.validate_flags(&flags)?;
        Ok((project, flags))
    }

    fn save_document(
        &self,
        path: &Path,
        project: &Project,
        flags: &LiveFlags,
        mode: WriteMode,
    ) -> Result<()> {
        project.validate()?;
        let mut pruned = flags.clone();
        project.prune_flags(&mut pruned);
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        fs.prepare_write(&norm, mode)?;
        fs.documents.insert(norm, (project.clone(), pruned));
        Ok(())
    }

    fn load_preset(&self, path: &Path) -> Result<RackPreset> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        let preset = fs
            .presets_by_path
            .get(&norm)
            .cloned()
            .with_context(|| format!("Opening preset {}", path.display()))?;
        preset.validate()?;
        Ok(preset)
    }

    fn save_preset(&self, path: &Path, preset: &RackPreset, mode: WriteMode) -> Result<()> {
        preset.validate()?;
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        fs.prepare_write(&norm, mode)?;
        fs.presets_by_path.insert(norm, preset.clone());
        Ok(())
    }

    fn discover_presets(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> PresetCatalog {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let mut roots = Vec::new();
        let mut add = |path: &Path| {
            let root = normalize_path(&fs.cwd, path);
            if fs.dirs.contains(&root) && !roots.contains(&root) {
                roots.push(root);
            }
        };
        if let Some(path) = project_path {
            if let Some(parent) = normalize_path(&fs.cwd, path).parent() {
                add(&parent.join("presets"));
            }
        }
        for dir in extra_dirs {
            add(dir);
        }
        for dir in &config.preset_dirs {
            if !dir.trim().is_empty() {
                add(Path::new(dir.trim()));
            }
        }
        let mut entries = Vec::new();
        let mut seen = BTreeSet::new();
        for root in &roots {
            for (path, preset) in &fs.presets_by_path {
                if !path.starts_with(root) {
                    continue;
                }
                let id = cadence_core::presets::preset_id_from_path(path);
                if seen.insert(id.clone()) {
                    entries.push(cadence_core::presets::PresetEntry {
                        id,
                        name: preset.name.clone(),
                        category: preset.category.clone(),
                        path: path.clone(),
                        patch: preset.patch.clone(),
                    });
                }
            }
        }
        for root in fs.presets.roots() {
            if !roots.contains(root) {
                roots.push(root.clone());
            }
        }
        entries.extend(
            fs.presets
                .entries()
                .iter()
                .filter(|e| seen.insert(e.id.clone()))
                .cloned(),
        );
        PresetCatalog::from_entries(roots, entries, fs.presets.warnings().to_vec())
    }

    fn discover_samples(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> SampleLibrary {
        let (project_dir, roots) = {
            let fs = self.state.read().expect("MemoryHostIo lock");
            let project_dir = project_path
                .and_then(|p| p.parent())
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| normalize_path(&fs.cwd, p))
                .unwrap_or_else(|| fs.cwd.clone());
            let mut roots: Vec<(Option<String>, PathBuf)> = Vec::new();
            let mut push_if_dir = |prefix: Option<&str>, candidate: PathBuf| {
                let norm = normalize_path(&fs.cwd, &candidate);
                if fs.dirs.contains(&norm) && !roots.iter().any(|(_, existing)| existing == &norm) {
                    roots.push((prefix.map(str::to_string), norm));
                }
            };
            for dir in extra_dirs {
                push_if_dir(None, dir.clone());
            }
            for raw_dir in &config.sample_dirs {
                let trimmed = raw_dir.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let expanded = if let Some(rest) = trimmed
                    .strip_prefix("~/")
                    .or_else(|| trimmed.strip_prefix("~\\"))
                {
                    fs.home_dir
                        .as_ref()
                        .map(|h| h.join(rest))
                        .unwrap_or_else(|| PathBuf::from(trimmed))
                } else if trimmed == "~" {
                    fs.home_dir
                        .clone()
                        .unwrap_or_else(|| PathBuf::from(trimmed))
                } else {
                    PathBuf::from(trimmed)
                };
                push_if_dir(None, expanded);
            }
            push_if_dir(None, fs.cwd.join("samples"));
            push_if_dir(Some("factory-samples"), fs.cwd.join("factory-samples"));
            if let Some(home) = &fs.home_dir {
                push_if_dir(None, home.join("Music").join("Samples"));
                push_if_dir(None, home.join("Samples"));
            }
            (project_dir, roots)
        };
        SampleLibrary::from_virtual_roots_with(roots, &project_dir, true, &SampleFolders(self))
    }

    fn load_filter_grooves(&self, roots: &[PathBuf]) -> FilterGrooveCatalog {
        FilterGrooveCatalog::discover_with(
            roots,
            |path| {
                self.is_file(path)
                    .then(|| self.load_filter_grooves_file(path))
            },
            || {
                self.state
                    .read()
                    .expect("MemoryHostIo lock")
                    .filter_grooves
                    .clone()
            },
        )
    }

    fn load_filter_grooves_file(&self, path: &Path) -> Result<FilterGrooveCatalog> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        fs.filter_grooves_by_path
            .get(&norm)
            .cloned()
            .with_context(|| format!("Opening Filter Groove Bank {}", path.display()))
    }

    fn save_filter_grooves_file(
        &self,
        path: &Path,
        grooves: &[FilterEnvPreset],
        mode: WriteMode,
    ) -> Result<FilterGrooveCatalog> {
        let catalog = FilterGrooveCatalog::from_grooves(grooves.to_vec())?;
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        fs.prepare_write(&norm, mode)?;
        let stored = catalog.with_source_path(norm.clone());
        fs.filter_grooves_by_path.insert(norm, stored.clone());
        Ok(stored)
    }

    fn load_midi_profile(&self, path: &Path) -> Result<MidiProfile> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        let profile = fs
            .midi_profiles
            .get(&norm)
            .cloned()
            .with_context(|| format!("Opening MIDI profile {}", path.display()))?;
        profile.validate()?;
        Ok(profile)
    }

    fn save_midi_profile(&self, path: &Path, profile: &MidiProfile, mode: WriteMode) -> Result<()> {
        profile.validate()?;
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        fs.prepare_write(&norm, mode)?;
        fs.midi_profiles.insert(norm, profile.clone());
        Ok(())
    }

    fn save_portable_bundle(
        &self,
        bundle: &PortableBundle,
        target_dir: &Path,
    ) -> Result<BundleReport> {
        self.publish_bundle(bundle, target_dir, None)
    }

    fn create_take_sink(&self, takes_dir: &Path) -> Result<(PathBuf, Box<dyn TakeJournalSink>)> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let dir = cadence_core::store::journal_directory(&normalize_path(&fs.cwd, takes_dir));
        ensure!(
            !dir.ancestors().any(|p| fs.has_file(p)),
            "Invalid journal directory {}",
            dir.display()
        );
        insert_ancestors(&mut fs.dirs, &dir);
        let target = loop {
            let seq = fs.take_seq;
            fs.take_seq = seq
                .checked_add(1)
                .context("Journal identity space exhausted")?;
            let path = dir.join(format!("take-{seq:020}.take.jsonl"));
            if !fs.has_file(&path) && !fs.dirs.contains(&path) {
                break path;
            }
        };
        let path = target.clone();
        let state = Arc::clone(&self.state);
        let sink = MemoryJournalSink::with_on_seal(move |take| {
            let mut fs = state.write().expect("MemoryHostIo lock");
            fs.prepare_write(&target, WriteMode::CreateNew)?;
            fs.journals.insert(target.clone());
            fs.takes.insert(target, take);
            Ok(())
        });
        Ok((path, Box::new(sink)))
    }

    fn load_take(&self, path: &Path, _recover: bool) -> Result<Take> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        fs.takes
            .get(&norm)
            .cloned()
            .with_context(|| format!("Opening take {}", path.display()))
    }

    fn save_take(&self, path: &Path, take: &Take, mode: WriteMode) -> Result<()> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        cadence_core::store::validate_take_destination(&norm)?;
        fs.prepare_write(&norm, mode)?;
        fs.takes.insert(norm, take.clone());
        Ok(())
    }

    fn prune_take_journals(&self, latest: &Path, max_keep: usize) -> Result<usize> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let latest = normalize_path(&fs.cwd, latest);
        ensure!(
            fs.journals.contains(&latest),
            "Missing sealed journal {}",
            latest.display()
        );
        let expired =
            cadence_core::store::expired_take_journals(&latest, max_keep, fs.journals.iter())?;
        let count = expired.len();
        for path in expired {
            fs.journals.remove(&path);
            fs.takes.remove(&path);
        }
        Ok(count)
    }

    fn load_sample_file(&self, path: &Path, label: Option<String>) -> Result<Arc<SampleData>> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        if let Some(sample) = fs.samples.get(&norm) {
            return Ok(Arc::clone(sample));
        }
        if let Some(bytes) = fs.files.get(&norm) {
            let name = norm
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Sample".into());
            let path_label = label.unwrap_or_else(|| norm.to_string_lossy().into_owned());
            return cadence_core::sampler::decode_sample_bytes(bytes, name, path_label, norm);
        }
        bail!("Virtual sample not found: {}", path.display())
    }

    fn peek_file_summary(&self, path: &Path) -> Option<FileMetadataSummary> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        if let Some((proj, _)) = fs.documents.get(&norm) {
            return Some(FileMetadataSummary::Project {
                title: proj.title.to_string(),
                bars: proj.bars.get(),
                bpm: proj.bpm.as_f64(),
                racks: proj.racks.len(),
                nodes: proj.nodes.len(),
            });
        }
        if let Some(prof) = fs.midi_profiles.get(&norm) {
            return Some(FileMetadataSummary::MidiProfile {
                name: prof.name.clone(),
                mappings: prof.mappings.len(),
            });
        }
        if let Some(cat) = fs.filter_grooves_by_path.get(&norm) {
            return Some(FileMetadataSummary::FilterGrooveBank { grooves: cat.len() });
        }
        if let Some(preset) = fs.presets_by_path.get(&norm) {
            return Some(FileMetadataSummary::RackPreset {
                name: preset.name.clone(),
                category: preset.category.clone(),
                zones: preset.patch.zones.len(),
            });
        }
        None
    }
}

/// Resolve existing aliases before appending the part of a destination that
/// does not exist yet. The same rule applies to a temporarily missing sample.
pub(crate) fn canonical_or_pending(io: &dyn HostIo, absolute: &Path) -> PathBuf {
    for ancestor in absolute.ancestors() {
        if let Ok(base) = io.canonicalize(ancestor) {
            if let Ok(tail) = absolute.strip_prefix(ancestor) {
                return normalize_path(&base, tail);
            }
        }
    }
    absolute.to_owned()
}

fn normalize_path(cwd: &Path, path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    let mut out = PathBuf::new();
    for comp in joined.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from("/")
    } else {
        out
    }
}

fn insert_ancestors(dirs: &mut BTreeSet<PathBuf>, dir: &Path) {
    for anc in dir.ancestors() {
        if !anc.as_os_str().is_empty() {
            dirs.insert(anc.to_path_buf());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_switch_replaces_local_samples_and_keeps_explicit_roots() {
        let io = MemoryHostIo::new("/virtual/session");
        io.insert_file("/virtual/first/samples/kick.wav", b"RIFF");
        io.insert_file("/virtual/second/samples/snare.wav", b"RIFF");
        io.insert_file("/virtual/shared/hat.wav", b"RIFF");
        let mut library = io.discover_samples(
            &[PathBuf::from("/virtual/shared")],
            Some(Path::new("/virtual/first/project.json")),
            &UserConfig::default(),
        );
        let names = |lib: &SampleLibrary| {
            lib.visible_entries()
                .map(|(_, e)| e.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&library), ["hat", "kick"]);
        library.rebase_with(Path::new("/virtual/second"), &SampleFolders(&io));
        assert_eq!(names(&library), ["hat", "snare"]);
        assert_eq!(
            library.project_directory(),
            Some(Path::new("/virtual/second"))
        );
    }

    #[test]
    fn memory_host_io_discover_samples_scans_virtual_dirs_via_rescan_with() {
        let io = MemoryHostIo::new("/virtual/work");
        io.insert_file("/virtual/work/samples/kick.wav", b"RIFF");
        io.insert_file("/virtual/extra/snare.wav", b"RIFF");
        io.insert_file("/virtual/cfg/hat.flac", b"fLaC");
        io.insert_file("/virtual/work/samples/notes.txt", b"ignore");

        let cfg = UserConfig {
            sample_dirs: vec!["/virtual/cfg".into()],
            ..UserConfig::default()
        };
        let lib = io.discover_samples(
            &[PathBuf::from("/virtual/extra")],
            Some(Path::new("/virtual/work/project.json")),
            &cfg,
        );
        let names: Vec<&str> = lib
            .visible_entries()
            .map(|(_, e)| e.name.as_str())
            .collect();
        assert_eq!(names, vec!["hat", "kick", "snare"]);
    }
}
