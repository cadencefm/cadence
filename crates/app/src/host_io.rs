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
use cadence_core::store::{FileIdentity, WriteMode};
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
pub fn find_import_format_by_ext(io: &dyn FileLookup, ext: &str) -> Option<ImportFormatSpec> {
    let trimmed = ext.trim_start_matches('.');
    io.supported_import_formats().into_iter().find(|spec| {
        spec.extensions
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(trimmed))
    })
}

/// Look up an enabled external import format for `path` from its file extension.
pub fn find_import_format_for_path(io: &dyn FileLookup, path: &Path) -> Option<ImportFormatSpec> {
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

/// Read-only path discovery, bounded file reads and format identification.
pub trait FileLookup: Send + Sync {
    fn current_dir(&self) -> Result<PathBuf>;
    /// Installed data root, independent of the open document and launch directory.
    fn bundled_root(&self) -> Option<PathBuf> {
        None
    }
    fn home_dir(&self) -> Option<PathBuf>;
    fn exists(&self, path: &Path) -> bool;
    fn is_dir(&self, path: &Path) -> bool;
    fn is_file(&self, path: &Path) -> bool;
    fn is_symlink(&self, _path: &Path) -> bool {
        false
    }
    fn is_case_insensitive_fs(&self, _path: &Path) -> bool {
        false
    }
    fn file_len(&self, path: &Path) -> Result<u64>;
    fn file_identity(&self, path: &Path) -> Result<FileIdentity>;
    fn canonicalize(&self, path: &Path) -> Result<PathBuf>;
    fn read_dir(&self, path: &Path) -> Result<Vec<DirEntryInfo>>;
    fn read_bounded(&self, path: &Path, max_bytes: u64) -> Result<Vec<u8>>;
    fn load_take(&self, path: &Path, recover: bool) -> Result<Take>;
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
}

/// Host services for operations that own publication or loading.
pub trait HostIo: FileLookup {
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

    fn load_filter_grooves(
        &self,
        bank_ref: Option<&cadence_core::filter_patterns::GrooveBankRef>,
        asset_base: &Path,
        roots: &[PathBuf],
    ) -> FilterGrooveCatalog;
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
    fn save_take(&self, path: &Path, take: &Take, mode: WriteMode) -> Result<()>;
    fn prune_take_journals(&self, latest: &Path, max_keep: usize) -> Result<usize>;

    fn load_sample_file(&self, path: &Path, label: Option<String>) -> Result<Arc<SampleData>>;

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

impl dyn FileLookup + '_ {
    pub(crate) fn bundled_examples_dir(&self) -> Option<PathBuf> {
        self.bundled_root().map(|root| root.join("examples"))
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

    pub(crate) fn paths_equivalent(&self, a: &Path, b: &Path) -> bool {
        let ra = self.resolve_for_compare(a);
        let rb = self.resolve_for_compare(b);
        let ci = self.is_case_insensitive_fs(&ra) || self.is_case_insensitive_fs(&rb);
        path_components_equal(&ra, &rb, ci)
    }

    pub(crate) fn path_within(&self, child: &Path, ancestor: &Path) -> bool {
        let rc = self.resolve_for_compare(child);
        let ra = self.resolve_for_compare(ancestor);
        let ci = self.is_case_insensitive_fs(&rc) || self.is_case_insensitive_fs(&ra);
        path_components_starts_with(&rc, &ra, ci)
    }

    fn resolve_for_compare(&self, path: &Path) -> PathBuf {
        let abs = if path.is_absolute() {
            path.to_owned()
        } else {
            self.current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_owned())
        };
        canonical_or_pending(self, &abs)
    }

    /// Canonical output for a single file or directory. Retain the requested leaf
    /// and reject paths which would overwrite resources owned by the session.
    pub(crate) fn resolve_output_path(
        &self,
        requested: &Path,
        project: Option<&Path>,
    ) -> Result<PathBuf> {
        let name = requested.file_name().context("Choose an output filename")?;
        let raw_parent = requested
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let abs_parent = if raw_parent.is_absolute() {
            raw_parent.to_path_buf()
        } else {
            self.current_dir()?.join(raw_parent)
        };
        ensure!(
            !self.is_symlink(&abs_parent),
            "Choose an output without redirection: {}",
            requested.display()
        );
        // A pending parent can contain ".." that exposes a second existing alias.
        let parent = canonical_or_pending(self, &abs_parent);
        let raw_target = parent.join(name);
        ensure!(
            !self.is_symlink(&raw_target),
            "Choose an output without redirection: {}",
            raw_target.display()
        );
        let target = if self.exists(&raw_target) {
            let canon = self.canonicalize(&raw_target)?;
            ensure!(
                self.paths_equivalent(&canon, &raw_target),
                "Choose an output without redirection: {}",
                raw_target.display()
            );
            canon
        } else {
            raw_target
        };
        if let Some(root) = self.bundled_presets_dir() {
            ensure!(
                !self.path_within(&target, &root),
                "Bundled presets are read-only. Choose a different output directory."
            );
        }
        ensure!(
            !self.paths_equivalent(&target, &self.config_path()),
            "Cannot replace the settings file with an output"
        );
        if let Some(project) = project {
            ensure!(
                !self.paths_equivalent(&target, project),
                "Cannot replace the open project with an output"
            );
        }
        Ok(target)
    }

    /// Keep known but disabled formats on the import path for their diagnostic.
    pub(crate) fn is_external_song(&self, path: &Path) -> bool {
        self.is_known_import_path(path) || find_import_format_for_path(self, path).is_some()
    }

    pub(crate) fn bundled_presets_dir(&self) -> Option<PathBuf> {
        self.bundled_root().map(|root| root.join("presets"))
    }
}

#[derive(Default)]
struct MemoryFs {
    cwd: PathBuf,
    bundled_root: Option<PathBuf>,
    home_dir: Option<PathBuf>,
    case_insensitive: bool,
    dirs: BTreeSet<PathBuf>,
    files: BTreeMap<PathBuf, Vec<u8>>,
    documents: BTreeMap<PathBuf, (Project, LiveFlags)>,
    presets_by_path: BTreeMap<PathBuf, RackPreset>,
    midi_profiles: BTreeMap<PathBuf, MidiProfile>,
    filter_grooves_by_path: BTreeMap<PathBuf, FilterGrooveCatalog>,
    takes: BTreeMap<PathBuf, Take>,
    identities: BTreeMap<PathBuf, FileIdentity>,
    next_inode: u64,
    journals: BTreeSet<PathBuf>,
    samples: HashMap<PathBuf, Arc<SampleData>>,
    saved_config: Option<UserConfig>,
    presets: PresetCatalog,
    filter_grooves: FilterGrooveCatalog,
    take_seq: u64,
    #[cfg(test)]
    take_seal_error: Option<std::io::ErrorKind>,
}

impl MemoryFs {
    fn resolve_key(&self, raw: &Path) -> PathBuf {
        let norm = normalize_path(&self.cwd, raw);
        if !self.case_insensitive {
            return norm;
        }
        if let Some(existing) = self
            .paths()
            .chain(self.dirs.iter())
            .find(|p| path_components_equal(p, &norm, true))
        {
            return existing.clone();
        }
        // Rewrite any existing ancestor prefix to its stored canonical casing.
        for ancestor in norm.ancestors().skip(1) {
            if let Some(existing) = self
                .dirs
                .iter()
                .find(|d| path_components_equal(d, ancestor, true))
            {
                if let Ok(tail) = norm.strip_prefix(ancestor) {
                    return normalize_path(existing, tail);
                }
            }
        }
        norm
    }

    fn stamp_identity(&mut self, key: &Path, len: u64, content_hash: u64) -> FileIdentity {
        self.next_inode = self.next_inode.wrapping_add(1).max(1);
        let id = FileIdentity {
            device: 1,
            inode: self.next_inode,
            len,
            modified_nanos: u128::from(self.next_inode),
            content_hash,
        };
        self.identities.insert(key.to_path_buf(), id);
        id
    }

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
        let ci = self.case_insensitive;
        !dir.ancestors()
            .any(|path| self.paths().any(|p| path_components_equal(p, path, ci)))
            && (!self.dirs.iter().any(|d| path_components_equal(d, dir, ci))
                || (!self.dirs.iter().any(|path| {
                    !path_components_equal(path, dir, ci)
                        && path_components_starts_with(path, dir, ci)
                }) && !self
                    .paths()
                    .any(|path| path_components_starts_with(path, dir, ci))))
    }

    fn remove_all_at(&mut self, norm: &Path) {
        self.files.remove(norm);
        self.documents.remove(norm);
        self.presets_by_path.remove(norm);
        self.midi_profiles.remove(norm);
        self.filter_grooves_by_path.remove(norm);
        self.takes.remove(norm);
        self.identities.remove(norm);
        self.journals.remove(norm);
        self.samples.remove(norm);
    }

    fn prepare_write(&mut self, norm: &Path, mode: WriteMode) -> Result<()> {
        ensure!(
            !self.dirs.contains(norm),
            "{} is a directory",
            norm.display()
        );
        match mode {
            WriteMode::CreateNew => {
                ensure!(!self.has_file(norm), "{} already exists", norm.display())
            }
            WriteMode::Replace => {}
            WriteMode::ReplaceMatching(expected) => {
                let actual = self.identities.get(norm).copied().with_context(|| {
                    format!(
                        "Destination disappeared before replacement: {}",
                        norm.display()
                    )
                })?;
                ensure!(
                    actual == expected,
                    "Destination {} changed since review; preserving competing file",
                    norm.display()
                );
            }
        }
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
    #[cfg(test)]
    pub(crate) fn fail_next_take_seal(&self, kind: std::io::ErrorKind) {
        self.state.write().unwrap().take_seal_error = Some(kind);
    }
    /// The edge host supplies its serializers for the same prepared bundle.
    pub fn publish_encoded_bundle(
        &self,
        bundle: &PortableBundle,
        target: &Path,
        encode_doc: impl FnOnce(&PortableBundle) -> Result<Vec<u8>>,
        encode_grooves: impl FnOnce(&[FilterEnvPreset]) -> Result<Vec<u8>>,
    ) -> Result<BundleReport> {
        let groove_bytes = if bundle.grooves().is_empty() {
            None
        } else {
            Some(encode_grooves(bundle.grooves())?)
        };
        self.publish_bundle(bundle, target, Some(encode_doc(bundle)?), groove_bytes)
    }

    /// Validate every source and claim the destination under the same lock.
    fn publish_bundle(
        &self,
        bundle: &PortableBundle,
        target: &Path,
        document: Option<Vec<u8>>,
        groove_bytes: Option<Vec<u8>>,
    ) -> Result<BundleReport> {
        use cadence_core::filter_patterns::MAX_FILTER_GROOVES_BYTES;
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
        ensure!(
            groove_bytes
                .as_ref()
                .is_none_or(|bytes| bytes.len() as u64 <= MAX_FILTER_GROOVES_BYTES),
            "Bundled filter grooves exceed {MAX_FILTER_GROOVES_BYTES} bytes"
        );
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let dir = fs.resolve_key(target);
        ensure!(
            fs.empty_destination(&dir),
            "Choose a new or empty folder for the bundle: {}",
            dir.display()
        );
        let report = bundle.report(&dir);
        let mut copies = Vec::with_capacity(bundle.files().len());
        for (source, name) in bundle.files() {
            let source_key = fs.resolve_key(source);
            let bytes = fs
                .files
                .get(&source_key)
                .with_context(|| format!("Reading bundle source {}", source.display()))?;
            PortableBundle::validate_sample_size(bytes.len() as u64)
                .with_context(|| format!("Bundling sample {}", source.display()))?;
            copies.push((report.samples_dir.join(name), bytes.clone()));
        }
        insert_ancestors(&mut fs.dirs, &report.samples_dir);
        for (dest, bytes) in copies {
            let len = bytes.len() as u64;
            let hash = hash_bytes(&bytes);
            fs.files.insert(dest.clone(), bytes);
            fs.stamp_identity(&dest, len, hash);
        }
        if !bundle.grooves().is_empty() {
            let presets_dir = PortableBundle::presets_dir(&dir);
            let grooves_path = PortableBundle::grooves_path(&dir);
            insert_ancestors(&mut fs.dirs, &presets_dir);
            match groove_bytes {
                Some(bytes) => {
                    let len = bytes.len() as u64;
                    let hash = hash_bytes(&bytes);
                    fs.files.insert(grooves_path.clone(), bytes);
                    fs.stamp_identity(&grooves_path, len, hash);
                }
                None => {
                    let catalog = FilterGrooveCatalog::from_grooves(bundle.grooves().to_vec())?
                        .with_source_path(grooves_path.clone());
                    let hash = hash_bytes(catalog.fingerprint().as_bytes());
                    fs.filter_grooves_by_path
                        .insert(grooves_path.clone(), catalog);
                    fs.stamp_identity(&grooves_path, 1, hash);
                }
            }
        }
        match document {
            Some(bytes) => {
                let len = bytes.len() as u64;
                let hash = hash_bytes(&bytes);
                fs.files.insert(report.project_path.clone(), bytes);
                fs.stamp_identity(&report.project_path, len, hash);
            }
            None => {
                fs.documents.insert(
                    report.project_path.clone(),
                    (bundle.project().clone(), bundle.flags().clone()),
                );
                fs.stamp_identity(&report.project_path, 1, 0);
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

    pub fn set_case_insensitive(&self, enabled: bool) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        fs.case_insensitive = enabled;
    }

    pub fn set_bundled_root(&self, path: impl AsRef<Path>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        fs.bundled_root = Some(fs.resolve_key(path.as_ref()));
    }

    pub fn insert_file(&self, path: impl AsRef<Path>, bytes: impl Into<Vec<u8>>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path.as_ref());
        let bytes = bytes.into();
        let len = bytes.len() as u64;
        let hash = hash_bytes(&bytes);
        fs.ensure_parent_dirs(&norm);
        fs.remove_all_at(&norm);
        fs.files.insert(norm.clone(), bytes);
        fs.stamp_identity(&norm, len, hash);
    }

    pub fn insert_document(&self, path: impl AsRef<Path>, project: Project, flags: LiveFlags) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path.as_ref());
        fs.ensure_parent_dirs(&norm);
        fs.documents.insert(norm.clone(), (project, flags));
        fs.stamp_identity(&norm, 1, 0);
    }

    pub fn saved_document(&self, path: impl AsRef<Path>) -> Option<(Project, LiveFlags)> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path.as_ref());
        fs.documents.get(&norm).cloned()
    }

    pub fn insert_preset(&self, path: impl AsRef<Path>, preset: RackPreset) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path.as_ref());
        fs.ensure_parent_dirs(&norm);
        fs.presets_by_path.insert(norm.clone(), preset);
        fs.stamp_identity(&norm, 1, 0);
    }

    pub fn saved_preset(&self, path: impl AsRef<Path>) -> Option<RackPreset> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path.as_ref());
        fs.presets_by_path.get(&norm).cloned()
    }

    pub fn insert_midi_profile(&self, path: impl AsRef<Path>, profile: MidiProfile) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path.as_ref());
        fs.ensure_parent_dirs(&norm);
        fs.midi_profiles.insert(norm.clone(), profile);
        fs.stamp_identity(&norm, 1, 0);
    }

    pub fn saved_midi_profile(&self, path: impl AsRef<Path>) -> Option<MidiProfile> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path.as_ref());
        fs.midi_profiles.get(&norm).cloned()
    }

    pub fn insert_filter_grooves_file(&self, path: impl AsRef<Path>, catalog: FilterGrooveCatalog) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path.as_ref());
        let hash = hash_bytes(catalog.fingerprint().as_bytes());
        fs.ensure_parent_dirs(&norm);
        fs.filter_grooves_by_path
            .insert(norm.clone(), catalog.with_source_path(norm.clone()));
        fs.stamp_identity(&norm, 1, hash);
    }

    pub fn saved_filter_grooves(&self, path: impl AsRef<Path>) -> Option<FilterGrooveCatalog> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path.as_ref());
        fs.filter_grooves_by_path.get(&norm).cloned()
    }

    pub fn insert_take(&self, path: impl AsRef<Path>, take: Take) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path.as_ref());
        fs.ensure_parent_dirs(&norm);
        fs.remove_all_at(&norm);
        fs.takes.insert(norm.clone(), take);
        fs.stamp_identity(&norm, 1, 0);
    }

    pub fn saved_take(&self, path: impl AsRef<Path>) -> Option<Take> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path.as_ref());
        fs.takes.get(&norm).cloned()
    }

    pub fn create_dir(&self, path: impl AsRef<Path>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path.as_ref());
        insert_ancestors(&mut fs.dirs, &norm);
    }

    pub fn set_home_dir(&self, path: impl AsRef<Path>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path.as_ref());
        insert_ancestors(&mut fs.dirs, &norm);
        fs.home_dir = Some(norm);
    }

    pub fn read_file(&self, path: impl AsRef<Path>) -> Option<Vec<u8>> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path.as_ref());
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
        let norm = fs.resolve_key(path.as_ref());
        fs.ensure_parent_dirs(&norm);
        fs.files.entry(norm.clone()).or_default();
        fs.samples.insert(norm.clone(), sample);
        fs.stamp_identity(&norm, 1, 0);
    }
}

impl FileLookup for MemoryHostIo {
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
        let norm = fs.resolve_key(path);
        fs.has_file(&norm) || fs.dirs.contains(&norm)
    }

    fn is_dir(&self, path: &Path) -> bool {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path);
        fs.dirs.contains(&norm)
    }

    fn is_file(&self, path: &Path) -> bool {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path);
        fs.has_file(&norm)
    }

    fn is_case_insensitive_fs(&self, _path: &Path) -> bool {
        self.state
            .read()
            .expect("MemoryHostIo lock")
            .case_insensitive
    }

    fn file_len(&self, path: &Path) -> Result<u64> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path);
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

    fn file_identity(&self, path: &Path) -> Result<FileIdentity> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path);
        fs.identities
            .get(&norm)
            .copied()
            .with_context(|| format!("Missing virtual file {}", path.display()))
    }

    fn canonicalize(&self, path: &Path) -> Result<PathBuf> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        Ok(fs.resolve_key(path))
    }

    fn read_dir(&self, path: &Path) -> Result<Vec<DirEntryInfo>> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let dir = fs.resolve_key(path);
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
        let norm = fs.resolve_key(path);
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

    fn load_take(&self, path: &Path, _recover: bool) -> Result<Take> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path);
        fs.takes
            .get(&norm)
            .cloned()
            .with_context(|| format!("Opening take {}", path.display()))
    }

    fn peek_file_summary(&self, path: &Path) -> Option<FileMetadataSummary> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path);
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
                zones: preset.patch.zones().len(),
            });
        }
        None
    }
}

impl HostIo for MemoryHostIo {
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
        let norm = fs.resolve_key(path);
        fs.prepare_write(&norm, mode)?;
        let len = payload.len() as u64;
        let hash = hash_bytes(payload);
        fs.files.insert(norm.clone(), payload.to_vec());
        fs.stamp_identity(&norm, len, hash);
        Ok(())
    }

    fn create_dir_all(&self, path: &Path) -> Result<()> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path);
        insert_ancestors(&mut fs.dirs, &norm);
        Ok(())
    }

    fn discard_take_journal(&self, path: &Path) -> Result<()> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path);
        ensure!(
            fs.journals.remove(&norm),
            "Journal identity changed, preserved {}",
            norm.display()
        );
        fs.takes.remove(&norm);
        fs.identities.remove(&norm);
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
        let norm = fs.resolve_key(path);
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
        let norm = fs.resolve_key(path);
        fs.prepare_write(&norm, mode)?;
        fs.documents.insert(norm.clone(), (project.clone(), pruned));
        fs.stamp_identity(&norm, 1, 0);
        Ok(())
    }

    fn load_preset(&self, path: &Path) -> Result<RackPreset> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path);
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
        let norm = fs.resolve_key(path);
        fs.prepare_write(&norm, mode)?;
        fs.presets_by_path.insert(norm.clone(), preset.clone());
        fs.stamp_identity(&norm, 1, 0);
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

    fn load_filter_grooves(
        &self,
        bank_ref: Option<&cadence_core::filter_patterns::GrooveBankRef>,
        asset_base: &Path,
        roots: &[PathBuf],
    ) -> FilterGrooveCatalog {
        FilterGrooveCatalog::discover_for_project(
            bank_ref,
            asset_base,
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
        let norm = fs.resolve_key(path);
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
        let norm = fs.resolve_key(path);
        fs.prepare_write(&norm, mode)?;
        let hash = hash_bytes(catalog.fingerprint().as_bytes());
        let stored = catalog.with_source_path(norm.clone());
        fs.filter_grooves_by_path
            .insert(norm.clone(), stored.clone());
        fs.stamp_identity(&norm, 1, hash);
        Ok(stored)
    }

    fn load_midi_profile(&self, path: &Path) -> Result<MidiProfile> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path);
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
        let norm = fs.resolve_key(path);
        fs.prepare_write(&norm, mode)?;
        fs.midi_profiles.insert(norm.clone(), profile.clone());
        fs.stamp_identity(&norm, 1, 0);
        Ok(())
    }

    fn save_portable_bundle(
        &self,
        bundle: &PortableBundle,
        target_dir: &Path,
    ) -> Result<BundleReport> {
        self.publish_bundle(bundle, target_dir, None, None)
    }

    fn create_take_sink(&self, takes_dir: &Path) -> Result<(PathBuf, Box<dyn TakeJournalSink>)> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let dir = cadence_core::store::journal_directory(&fs.resolve_key(takes_dir));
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
            #[cfg(test)]
            if let Some(kind) = fs.take_seal_error.take() {
                return Err(std::io::Error::from(kind).into());
            }
            fs.prepare_write(&target, WriteMode::CreateNew)?;
            fs.journals.insert(target.clone());
            fs.takes.insert(target.clone(), take);
            fs.stamp_identity(&target, 1, 0);
            Ok(())
        });
        Ok((path, Box::new(sink)))
    }

    fn save_take(&self, path: &Path, take: &Take, mode: WriteMode) -> Result<()> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path);
        cadence_core::store::validate_take_destination(&norm)?;
        fs.prepare_write(&norm, mode)?;
        fs.takes.insert(norm.clone(), take.clone());
        fs.stamp_identity(&norm, 1, 0);
        Ok(())
    }

    fn prune_take_journals(&self, latest: &Path, max_keep: usize) -> Result<usize> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let latest = fs.resolve_key(latest);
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
            fs.identities.remove(&path);
        }
        Ok(count)
    }

    fn load_sample_file(&self, path: &Path, label: Option<String>) -> Result<Arc<SampleData>> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = fs.resolve_key(path);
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
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn component_eq(a: Component<'_>, b: Component<'_>, case_insensitive: bool) -> bool {
    if !case_insensitive {
        return a == b;
    }
    match (a, b) {
        (Component::Normal(x), Component::Normal(y)) => x
            .to_string_lossy()
            .eq_ignore_ascii_case(&y.to_string_lossy()),
        (Component::Prefix(x), Component::Prefix(y)) => x
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&y.as_os_str().to_string_lossy()),
        (x, y) => x == y,
    }
}

fn path_components_equal(a: &Path, b: &Path, case_insensitive: bool) -> bool {
    let mut ia = a.components();
    let mut ib = b.components();
    loop {
        match (ia.next(), ib.next()) {
            (Some(ca), Some(cb)) => {
                if !component_eq(ca, cb, case_insensitive) {
                    return false;
                }
            }
            (None, None) => return true,
            _ => return false,
        }
    }
}

fn path_components_starts_with(child: &Path, ancestor: &Path, case_insensitive: bool) -> bool {
    let mut ic = child.components();
    for ca in ancestor.components() {
        let Some(cc) = ic.next() else {
            return false;
        };
        if !component_eq(cc, ca, case_insensitive) {
            return false;
        }
    }
    true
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
