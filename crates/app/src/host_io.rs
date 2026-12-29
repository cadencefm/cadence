//! Narrow host I/O abstraction owned by `cadence-app`.
//!
//! All filesystem, environment, document, preset, groove bank, MIDI profile,
//! config, take, bundle, and sample-file I/O inside `cadence-app` routes
//! through [`HostIo`] via typed domain snapshots, keeping the controller free
//! of direct OS filesystem calls and on-disk serialization codecs, and 100%
//! testable in memory via [`MemoryHostIo`]. Every write takes an [`Approved`] destination, so
//! replacing a file is decided in one place.

use crate::saving::Approved;
use anyhow::{bail, ensure, Context, Result};
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::{FilterEnvPreset, FilterGrooveCatalog};
use cadence_core::material::Project;
use cadence_core::midi_map::{MidiProfile, MidiProfileCatalog, MidiProfileFind};
use cadence_core::mixer::LiveFlags;
use cadence_core::presets::{PresetCatalog, RackPreset};
use cadence_core::rack::ModuleSampleKey;
use cadence_core::sampler::{SampleData, SampleLibrary};
use cadence_core::store::{BundleFolder, BundleReport, Destination};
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
    /// Installed example directory, independent of the open document and launch directory.
    fn bundled_examples_dir(&self) -> Option<PathBuf> {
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
    fn write_atomic(&self, to: &Approved, max_bytes: u64, payload: &[u8]) -> Result<()>;
    fn create_dir_all(&self, path: &Path) -> Result<()>;
    fn remove_file(&self, path: &Path) -> Result<()>;

    fn config_path(&self) -> PathBuf;
    fn save_user_config(&self, config: &UserConfig) -> Result<PathBuf>;

    fn load_document(&self, path: &Path) -> Result<(Project, LiveFlags)>;
    fn save_document(&self, to: &Approved, project: &Project, flags: &LiveFlags) -> Result<()>;

    fn load_preset(&self, path: &Path) -> Result<RackPreset>;
    fn save_preset(&self, to: &Approved, preset: &RackPreset) -> Result<()>;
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
        bank: &Approved,
        grooves: &[FilterEnvPreset],
    ) -> Result<FilterGrooveCatalog>;

    fn discover_midi_profiles(&self) -> MidiProfileCatalog;
    fn load_midi_profile(&self, path: &Path) -> Result<MidiProfile>;
    fn save_midi_profile(&self, to: &Approved, profile: &MidiProfile) -> Result<()>;

    fn save_portable_bundle(
        &self,
        project: &Project,
        flags: &LiveFlags,
        asset_base: &Path,
        library: &SampleLibrary,
        resolved: &HashMap<ModuleSampleKey, PathBuf>,
        folder: &Approved,
    ) -> Result<BundleReport>;

    fn next_session_take_path(&self, takes_dir: &Path) -> Result<PathBuf>;
    /// Start a file for a take as it is played. The name must be a new one.
    fn open_take_sink(&self, to: &Approved) -> Result<Box<dyn TakeJournalSink>>;
    fn load_take(&self, path: &Path, recover: bool) -> Result<Take>;
    fn save_take(&self, to: &Approved, take: &Take) -> Result<()>;
    fn prune_takes_dir(&self, takes_dir: &Path, max_keep: usize) -> Result<usize>;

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

impl<T: HostIo + ?Sized> HostIo for Arc<T> {
    fn current_dir(&self) -> Result<PathBuf> {
        (**self).current_dir()
    }
    fn bundled_examples_dir(&self) -> Option<PathBuf> {
        (**self).bundled_examples_dir()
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
    fn write_atomic(&self, to: &Approved, max_bytes: u64, payload: &[u8]) -> Result<()> {
        (**self).write_atomic(to, max_bytes, payload)
    }
    fn create_dir_all(&self, path: &Path) -> Result<()> {
        (**self).create_dir_all(path)
    }
    fn remove_file(&self, path: &Path) -> Result<()> {
        (**self).remove_file(path)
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
    fn save_document(&self, to: &Approved, project: &Project, flags: &LiveFlags) -> Result<()> {
        (**self).save_document(to, project, flags)
    }
    fn load_preset(&self, path: &Path) -> Result<RackPreset> {
        (**self).load_preset(path)
    }
    fn save_preset(&self, to: &Approved, preset: &RackPreset) -> Result<()> {
        (**self).save_preset(to, preset)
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
        bank: &Approved,
        grooves: &[FilterEnvPreset],
    ) -> Result<FilterGrooveCatalog> {
        (**self).save_filter_grooves_file(bank, grooves)
    }
    fn discover_midi_profiles(&self) -> MidiProfileCatalog {
        (**self).discover_midi_profiles()
    }
    fn load_midi_profile(&self, path: &Path) -> Result<MidiProfile> {
        (**self).load_midi_profile(path)
    }
    fn save_midi_profile(&self, to: &Approved, profile: &MidiProfile) -> Result<()> {
        (**self).save_midi_profile(to, profile)
    }
    fn save_portable_bundle(
        &self,
        project: &Project,
        flags: &LiveFlags,
        asset_base: &Path,
        library: &SampleLibrary,
        resolved: &HashMap<ModuleSampleKey, PathBuf>,
        folder: &Approved,
    ) -> Result<BundleReport> {
        (**self).save_portable_bundle(project, flags, asset_base, library, resolved, folder)
    }
    fn next_session_take_path(&self, takes_dir: &Path) -> Result<PathBuf> {
        (**self).next_session_take_path(takes_dir)
    }
    fn open_take_sink(&self, to: &Approved) -> Result<Box<dyn TakeJournalSink>> {
        (**self).open_take_sink(to)
    }
    fn load_take(&self, path: &Path, recover: bool) -> Result<Take> {
        (**self).load_take(path, recover)
    }
    fn save_take(&self, to: &Approved, take: &Take) -> Result<()> {
        (**self).save_take(to, take)
    }
    fn prune_takes_dir(&self, takes_dir: &Path, max_keep: usize) -> Result<usize> {
        (**self).prune_takes_dir(takes_dir, max_keep)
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
    bundled_examples: Option<PathBuf>,
    home_dir: Option<PathBuf>,
    dirs: BTreeSet<PathBuf>,
    files: BTreeMap<PathBuf, Vec<u8>>,
    documents: BTreeMap<PathBuf, (Project, LiveFlags)>,
    presets_by_path: BTreeMap<PathBuf, RackPreset>,
    midi_profiles: BTreeMap<PathBuf, MidiProfile>,
    controllers: Vec<MidiProfileFind>,
    filter_grooves_by_path: BTreeMap<PathBuf, FilterGrooveCatalog>,
    takes: BTreeMap<PathBuf, Take>,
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

    fn all_file_paths(&self) -> BTreeSet<PathBuf> {
        self.files
            .keys()
            .chain(self.documents.keys())
            .chain(self.presets_by_path.keys())
            .chain(self.midi_profiles.keys())
            .chain(self.filter_grooves_by_path.keys())
            .chain(self.takes.keys())
            .cloned()
            .collect()
    }

    fn remove_all_at(&mut self, norm: &Path) {
        self.files.remove(norm);
        self.documents.remove(norm);
        self.presets_by_path.remove(norm);
        self.midi_profiles.remove(norm);
        self.filter_grooves_by_path.remove(norm);
        self.takes.remove(norm);
        self.samples.remove(norm);
    }

    /// Where `to` is written, once the file already there may be replaced.
    fn place(&mut self, to: &Destination) -> Result<PathBuf> {
        let norm = normalize_path(&self.cwd, to.path());
        ensure!(
            to.replaces() || !self.has_file(&norm),
            "{} already exists",
            to.path().display()
        );
        self.make_room(&norm);
        Ok(norm)
    }

    /// A path holds one file, whatever kind it was before.
    fn make_room(&mut self, norm: &Path) {
        self.remove_all_at(norm);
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

    pub fn set_bundled_examples_dir(&self, path: impl AsRef<Path>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        fs.bundled_examples = Some(normalize_path(&fs.cwd, path.as_ref()));
    }

    pub fn insert_file(&self, path: impl AsRef<Path>, bytes: impl Into<Vec<u8>>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.make_room(&norm);
        fs.files.insert(norm, bytes.into());
    }

    pub fn insert_document(&self, path: impl AsRef<Path>, project: Project, flags: LiveFlags) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.make_room(&norm);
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
        fs.make_room(&norm);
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
        fs.make_room(&norm);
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
        fs.make_room(&norm);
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
        fs.make_room(&norm);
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

    /// What a look through the `controllers` folders finds after the profiles saved in the
    /// musician's own.
    pub fn set_controllers(&self, controllers: impl IntoIterator<Item = MidiProfileFind>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        fs.controllers = controllers.into_iter().collect();
    }

    pub fn set_filter_grooves(&self, filter_grooves: FilterGrooveCatalog) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        fs.filter_grooves = filter_grooves;
    }

    pub fn insert_sample(&self, path: impl AsRef<Path>, sample: Arc<SampleData>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        fs.make_room(&norm);
        fs.files.entry(norm.clone()).or_default();
        fs.samples.insert(norm, sample);
    }
}

impl HostIo for MemoryHostIo {
    fn current_dir(&self) -> Result<PathBuf> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        Ok(fs.cwd.clone())
    }

    fn bundled_examples_dir(&self) -> Option<PathBuf> {
        self.state
            .read()
            .expect("MemoryHostIo lock")
            .bundled_examples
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

    fn write_atomic(&self, to: &Approved, max_bytes: u64, payload: &[u8]) -> Result<()> {
        ensure!(
            payload.len() as u64 <= max_bytes,
            "Refusing to write {} ({} bytes exceeds {max_bytes} byte limit)",
            to.path().display(),
            payload.len()
        );
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.place(to)?;
        fs.samples.remove(&norm);
        fs.files.insert(norm, payload.to_vec());
        Ok(())
    }

    fn create_dir_all(&self, path: &Path) -> Result<()> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        insert_ancestors(&mut fs.dirs, &norm);
        Ok(())
    }

    fn remove_file(&self, path: &Path) -> Result<()> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        fs.remove_all_at(&norm);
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

    fn save_document(&self, to: &Approved, project: &Project, flags: &LiveFlags) -> Result<()> {
        project.validate()?;
        let mut pruned = flags.clone();
        project.prune_flags(&mut pruned);
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.place(to)?;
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

    fn save_preset(&self, to: &Approved, preset: &RackPreset) -> Result<()> {
        preset.validate()?;
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.place(to)?;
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
        if fs.presets_by_path.is_empty() {
            return fs.presets.clone();
        }
        let mut roots: Vec<PathBuf> = fs.presets.roots().to_vec();
        for dir in extra_dirs {
            roots.push(normalize_path(&fs.cwd, dir));
        }
        for dir in &config.preset_dirs {
            roots.push(normalize_path(&fs.cwd, Path::new(dir)));
        }
        if let Some(proj) = project_path {
            let norm_proj = normalize_path(&fs.cwd, proj);
            if let Some(parent) = norm_proj.parent() {
                roots.push(parent.join("presets"));
            }
        }
        let mut entries: Vec<cadence_core::presets::PresetEntry> = fs.presets.entries().to_vec();
        for (path, preset) in &fs.presets_by_path {
            if !roots.iter().any(|root| path.starts_with(root)) {
                continue;
            }
            let id = cadence_core::presets::preset_id_from_path(path);
            entries.retain(|e| e.path != *path);
            entries.push(cadence_core::presets::PresetEntry {
                id,
                name: preset.name.clone(),
                category: preset.category.clone(),
                path: path.clone(),
                patch: preset.patch.clone(),
            });
        }
        PresetCatalog::from_entries(
            fs.presets.roots().to_vec(),
            entries,
            fs.presets.warnings().to_vec(),
        )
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
        let fs = self.state.read().expect("MemoryHostIo lock");
        for root in roots {
            let candidate = normalize_path(&fs.cwd, &root.join("filter_grooves.json"));
            if let Some(cat) = fs.filter_grooves_by_path.get(&candidate) {
                return cat.clone();
            }
        }
        fs.filter_grooves.clone()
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
        bank: &Approved,
        grooves: &[FilterEnvPreset],
    ) -> Result<FilterGrooveCatalog> {
        let catalog = FilterGrooveCatalog::from_grooves(grooves.to_vec())?;
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.place(bank)?;
        let stored = catalog.with_source_path(norm.clone());
        fs.filter_grooves_by_path.insert(norm, stored.clone());
        Ok(stored)
    }

    fn discover_midi_profiles(&self) -> MidiProfileCatalog {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let own = normalize_path(&fs.cwd, Path::new("controllers"));
        let saved = fs.midi_profiles.iter();
        let finds: Vec<_> = saved
            .filter(|(file, _)| file.starts_with(&own))
            .map(|(file, profile)| MidiProfileFind::Profile {
                file: file.clone(),
                profile: profile.clone(),
            })
            .chain(fs.controllers.iter().cloned())
            .collect();
        MidiProfileCatalog::new(Some(own), finds)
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

    fn save_midi_profile(&self, to: &Approved, profile: &MidiProfile) -> Result<()> {
        profile.validate()?;
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.place(to)?;
        fs.midi_profiles.insert(norm, profile.clone());
        Ok(())
    }

    fn save_portable_bundle(
        &self,
        project: &Project,
        flags: &LiveFlags,
        _asset_base: &Path,
        _library: &SampleLibrary,
        _resolved: &HashMap<ModuleSampleKey, PathBuf>,
        folder: &Approved,
    ) -> Result<BundleReport> {
        project.validate()?;
        let BundleFolder {
            project: project_path,
            samples: samples_dir,
        } = BundleFolder::at(&self.canonicalize(folder.path())?);
        self.save_document(&folder.bundled_song(), project, flags)?;
        self.create_dir_all(&samples_dir)?;
        Ok(BundleReport {
            project_path,
            samples_dir,
            samples_copied: 0,
            missing_samples: Vec::new(),
        })
    }

    fn next_session_take_path(&self, takes_dir: &Path) -> Result<PathBuf> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let dir = normalize_path(&fs.cwd, takes_dir);
        insert_ancestors(&mut fs.dirs, &dir);
        let seq = fs.take_seq;
        fs.take_seq += 1;
        Ok(dir.join(format!("take-{seq:06}.take.jsonl")))
    }

    fn open_take_sink(&self, to: &Approved) -> Result<Box<dyn TakeJournalSink>> {
        self.state.write().expect("MemoryHostIo lock").place(to)?;
        let (state, to) = (Arc::clone(&self.state), to.clone());
        Ok(Box::new(MemoryJournalSink::with_on_seal(move |take| {
            let mut fs = state.write().expect("MemoryHostIo lock");
            let target = fs.place(&to)?;
            fs.takes.insert(target, take);
            Ok(())
        })))
    }

    fn load_take(&self, path: &Path, _recover: bool) -> Result<Take> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        fs.takes
            .get(&norm)
            .cloned()
            .with_context(|| format!("Opening take {}", path.display()))
    }

    fn save_take(&self, to: &Approved, take: &Take) -> Result<()> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.place(to)?;
        fs.takes.insert(norm, take.clone());
        Ok(())
    }

    fn prune_takes_dir(&self, takes_dir: &Path, max_keep: usize) -> Result<usize> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let dir = normalize_path(&fs.cwd, takes_dir);
        let mut take_files: Vec<PathBuf> = fs
            .all_file_paths()
            .into_iter()
            .filter(|p| {
                p.parent() == Some(dir.as_path())
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with(".take.jsonl"))
            })
            .collect();
        if take_files.len() <= max_keep {
            return Ok(0);
        }
        take_files.sort();
        let remove_count = take_files.len() - max_keep;
        for old in take_files.into_iter().take(remove_count) {
            fs.remove_all_at(&old);
        }
        Ok(remove_count)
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

/// Resolve symlinks through the deepest existing ancestor. A new save
/// folder or a missing sample may still have a relative tail.
pub(crate) fn canonical_location(io: &dyn HostIo, path: &Path) -> PathBuf {
    for prefix in path.ancestors() {
        if let Ok(root) = io.canonicalize(prefix) {
            if let Ok(tail) = path.strip_prefix(prefix) {
                return normalize_path(&root, tail);
            }
        }
    }
    normalize_path(Path::new(""), path)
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
    fn a_recording_never_starts_over_a_file_that_is_there() {
        let io = MemoryHostIo::new("/virtual/session");
        let path = "/virtual/session/set.take.jsonl";
        io.insert_file(path, b"theirs");
        assert!(io.open_take_sink(&Approved::unused(path)).is_err());
        assert_eq!(io.read_file(path).unwrap(), b"theirs");
    }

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
