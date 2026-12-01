//! Pure in-memory [`HostIo`] implementation (`MemoryHostIo`) for hermetic tests.

use super::{
    portable_bundle_impl, scan_preset_dir, AssetRootKind, GraphBundleReport, HostIo,
    SampleCatalogEntry, SubgraphPresetEntry,
};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::config::UserConfig;
use cadence_core::graph::Project;
use cadence_core::runtime::AudioInventory;
use cadence_core::sampler::{
    decode_sample_bytes, is_supported_sample_ext, SampleData, SampleLibrary,
};
use cadence_core::store::DirEntryInfo;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, RwLock};

#[derive(Default)]
struct MemoryFs {
    cwd: PathBuf,
    home_dir: Option<PathBuf>,
    dirs: BTreeSet<PathBuf>,
    files: BTreeMap<PathBuf, Vec<u8>>,
    samples: HashMap<PathBuf, Arc<SampleData>>,
    presets: Vec<SubgraphPresetEntry>,
    rbs_fixtures: HashMap<PathBuf, Project>,
    saved_config: Option<UserConfig>,
    inventory: AudioInventory,
}

/// Pure in-memory [`HostIo`] implementation for fast, hermetic unit and integration tests.
#[derive(Clone)]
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

    pub fn insert_file(&self, path: impl AsRef<Path>, bytes: impl Into<Vec<u8>>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        if let Some(parent) = norm.parent() {
            insert_ancestors(&mut fs.dirs, parent);
        }
        fs.samples.remove(&norm);
        fs.files.insert(norm, bytes.into());
    }

    pub fn read_file(&self, path: impl AsRef<Path>) -> Option<Vec<u8>> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        fs.files
            .get(&normalize_path(&fs.cwd, path.as_ref()))
            .cloned()
    }

    pub fn insert_sample(&self, path: impl AsRef<Path>, sample: Arc<SampleData>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        if let Some(parent) = norm.parent() {
            insert_ancestors(&mut fs.dirs, parent);
        }
        fs.files.entry(norm.clone()).or_default();
        fs.samples.insert(norm, sample);
    }

    pub fn insert_preset(&self, entry: SubgraphPresetEntry) {
        self.state
            .write()
            .expect("MemoryHostIo lock")
            .presets
            .push(entry);
    }

    pub fn insert_rbs_fixture(&self, path: impl AsRef<Path>, project: Project) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        if let Some(parent) = norm.parent() {
            insert_ancestors(&mut fs.dirs, parent);
        }
        fs.files.entry(norm.clone()).or_default();
        fs.rbs_fixtures.insert(norm, project);
    }

    pub fn set_audio_inventory(&self, inventory: AudioInventory) {
        self.state.write().expect("MemoryHostIo lock").inventory = inventory;
    }

    pub fn saved_config(&self) -> Option<UserConfig> {
        self.state
            .read()
            .expect("MemoryHostIo lock")
            .saved_config
            .clone()
    }
}

impl HostIo for MemoryHostIo {
    fn current_dir(&self) -> Result<PathBuf> {
        Ok(self.state.read().expect("MemoryHostIo lock").cwd.clone())
    }
    fn home_dir(&self) -> Option<PathBuf> {
        self.state
            .read()
            .expect("MemoryHostIo lock")
            .home_dir
            .clone()
    }
    fn exists(&self, path: &Path) -> bool {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        fs.files.contains_key(&norm) || fs.dirs.contains(&norm)
    }
    fn is_dir(&self, path: &Path) -> bool {
        let fs = self.state.read().expect("MemoryHostIo lock");
        fs.dirs.contains(&normalize_path(&fs.cwd, path))
    }
    fn is_file(&self, path: &Path) -> bool {
        let fs = self.state.read().expect("MemoryHostIo lock");
        fs.files.contains_key(&normalize_path(&fs.cwd, path))
    }
    fn file_len(&self, path: &Path) -> Result<u64> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let bytes = fs
            .files
            .get(&normalize_path(&fs.cwd, path))
            .with_context(|| format!("Missing virtual file {}", path.display()))?;
        Ok(bytes.len() as u64)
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
        for f in fs.files.keys() {
            if f.parent() == Some(dir.as_path()) {
                if let Some(name) = f.file_name().and_then(|n| n.to_str()) {
                    entries.push(DirEntryInfo {
                        path: f.clone(),
                        file_name: name.to_string(),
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
        let bytes = fs
            .files
            .get(&normalize_path(&fs.cwd, path))
            .with_context(|| format!("Opening {}", path.display()))?;
        ensure!(
            bytes.len() as u64 <= max_bytes,
            "{} exceeds {max_bytes} byte limit",
            path.display()
        );
        Ok(bytes.clone())
    }
    fn write_atomic(&self, path: &Path, max_bytes: u64, payload: &[u8]) -> Result<()> {
        ensure!(
            payload.len() as u64 <= max_bytes,
            "Refusing to write {} ({} bytes exceeds {max_bytes} byte limit)",
            path.display(),
            payload.len()
        );
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path);
        if let Some(parent) = norm.parent() {
            insert_ancestors(&mut fs.dirs, parent);
        }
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
        fs.files.remove(&norm);
        Ok(())
    }
    fn config_path(&self) -> PathBuf {
        self.state
            .read()
            .expect("MemoryHostIo lock")
            .cwd
            .join("config.json")
    }
    fn save_user_config(&self, config: &UserConfig) -> Result<PathBuf> {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let path = fs.cwd.join("config.json");
        let mut bytes = serde_json::to_vec_pretty(config)?;
        bytes.push(b'\n');
        fs.saved_config = Some(config.clone());
        fs.files.insert(path.clone(), bytes);
        Ok(path)
    }
    fn audio_inventory(&self) -> AudioInventory {
        self.state
            .read()
            .expect("MemoryHostIo lock")
            .inventory
            .clone()
    }
    fn discover_samples(
        &self,
        _extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        _config: &UserConfig,
    ) -> SampleLibrary {
        let proj_dir = project_path
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.state.read().expect("MemoryHostIo lock").cwd.clone());
        SampleLibrary::empty_virtual(proj_dir)
    }
    fn discover_sample_entries(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        _config: &UserConfig,
    ) -> Vec<SampleCatalogEntry> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        let proj_dir = project_path
            .and_then(Path::parent)
            .map(|p| normalize_path(&fs.cwd, p));
        let mut paths: BTreeSet<PathBuf> = fs.samples.keys().cloned().collect();
        for p in fs.files.keys() {
            if is_supported_sample_ext(p) {
                paths.insert(p.clone());
            }
        }
        paths
            .into_iter()
            .map(|path| {
                let name = path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "sample.wav".into());
                let (root, label) =
                    if let Some(pd) = proj_dir.as_ref().filter(|pd| path.starts_with(pd)) {
                        let rel = path
                            .strip_prefix(pd)
                            .unwrap_or(&path)
                            .to_string_lossy()
                            .into_owned();
                        (AssetRootKind::Project, rel)
                    } else if extra_dirs
                        .iter()
                        .any(|ed| path.starts_with(normalize_path(&fs.cwd, ed)))
                    {
                        (AssetRootKind::Factory, path.to_string_lossy().into_owned())
                    } else {
                        (AssetRootKind::User, path.to_string_lossy().into_owned())
                    };
                SampleCatalogEntry {
                    name,
                    label,
                    root,
                    path,
                }
            })
            .collect()
    }
    fn discover_subgraph_presets(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> Vec<SubgraphPresetEntry> {
        let mut out = self
            .state
            .read()
            .expect("MemoryHostIo lock")
            .presets
            .clone();
        if let Some(proj_dir) = project_path.and_then(Path::parent) {
            scan_preset_dir(
                self,
                &proj_dir.join("presets"),
                AssetRootKind::Project,
                &mut out,
            );
        }
        for dir in extra_dirs {
            scan_preset_dir(self, dir, AssetRootKind::Factory, &mut out);
        }
        for raw in &config.preset_dirs {
            scan_preset_dir(self, Path::new(raw), AssetRootKind::User, &mut out);
        }
        out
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
            return decode_sample_bytes(bytes, name, path_label, norm);
        }
        bail!("Virtual sample not found: {}", path.display())
    }
    fn save_portable_bundle(
        &self,
        project: &Project,
        library: &SampleLibrary,
        target_dir: &Path,
    ) -> Result<GraphBundleReport> {
        portable_bundle_impl(self, project, library, target_dir)
    }
    fn import_rbs(&self, path: &Path) -> Result<Project> {
        let fs = self.state.read().expect("MemoryHostIo lock");
        fs.rbs_fixtures
            .get(&normalize_path(&fs.cwd, path))
            .cloned()
            .with_context(|| format!("Virtual .rbs fixture not found: {}", path.display()))
    }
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
