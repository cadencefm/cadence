//! Pure in-memory [`HostIo`] implementation (`MemoryHostIo`) for hermetic tests.

use super::{
    discover_takes_via_io, merge_factory_subgraph_presets, preset_search_roots, scan_preset_dir,
    AssetRootKind, GraphBundleReport, HostIo, SampleCatalogEntry, SubgraphPresetEntry,
    TakeCatalogEntry, BUNDLE_EXTENSION, BUNDLE_PROJECT_FILE,
};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::config::UserConfig;
use cadence_core::graph::{
    parse_project_json, serialize_project_json, NodeBody, NodeId, Project, MAX_PROJECT_BYTES,
};
use cadence_core::runtime::AudioInventory;
use cadence_core::sampler::{
    decode_sample_bytes, is_supported_sample_ext, SampleData, SampleLibrary, MAX_SAMPLE_FILE_BYTES,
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
    external_fixtures: HashMap<PathBuf, Project>,
    saved_config: Option<UserConfig>,
    inventory: AudioInventory,
    midi_in_ports: Vec<String>,
    midi_out_ports: Vec<String>,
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

    pub fn insert_take(&self, path: impl AsRef<Path>, take: &cadence_core::take::Take) {
        let bytes = take.to_jsonl_bytes().expect("valid Take serialization");
        self.insert_file(path, bytes);
    }

    pub fn insert_external_fixture(&self, path: impl AsRef<Path>, project: Project) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        let norm = normalize_path(&fs.cwd, path.as_ref());
        if let Some(parent) = norm.parent() {
            insert_ancestors(&mut fs.dirs, parent);
        }
        fs.files.entry(norm.clone()).or_default();
        fs.external_fixtures.insert(norm, project);
    }

    pub fn set_audio_inventory(&self, inventory: AudioInventory) {
        self.state.write().expect("MemoryHostIo lock").inventory = inventory;
    }

    pub fn set_midi_ports(&self, inputs: Vec<String>, outputs: Vec<String>) {
        let mut fs = self.state.write().expect("MemoryHostIo lock");
        fs.midi_in_ports = inputs;
        fs.midi_out_ports = outputs;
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
    fn midi_input_ports(&self) -> Vec<String> {
        self.state
            .read()
            .expect("MemoryHostIo lock")
            .midi_in_ports
            .clone()
    }
    fn midi_output_ports(&self) -> Vec<String> {
        self.state
            .read()
            .expect("MemoryHostIo lock")
            .midi_out_ports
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
        let mut visited_dirs = BTreeSet::new();
        for (root_kind, dir) in preset_search_roots(extra_dirs, project_path, config, false) {
            scan_preset_dir(self, &dir, root_kind, &mut visited_dirs, &mut out);
        }
        merge_factory_subgraph_presets(&mut out);
        out
    }
    fn discover_takes(&self, project_path: Option<&Path>) -> Vec<TakeCatalogEntry> {
        let mut entries = discover_takes_via_io(self, project_path);
        let seen: BTreeSet<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
        let fs = self.state.read().expect("MemoryHostIo lock");
        let mut extra: Vec<(PathBuf, Vec<u8>)> = fs
            .files
            .iter()
            .filter(|(p, _)| {
                !seen.contains(*p)
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with(".take.jsonl"))
            })
            .map(|(p, b)| (p.clone(), b.clone()))
            .collect();
        extra.sort_by(|a, b| b.0.cmp(&a.0));
        drop(fs);
        for (path, bytes) in extra {
            if let Ok(take) = cadence_core::take::Take::from_jsonl_bytes(&bytes, true) {
                entries.push(TakeCatalogEntry::from_take(path, &take, bytes.len() as u64));
            }
        }
        entries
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
    fn load_project_or_bundle(&self, path: &Path) -> Result<(Project, PathBuf)> {
        let norm = self.canonicalize(path)?;
        let is_bundle_dir = self.is_dir(&norm)
            || (!self.is_file(&norm)
                && norm
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case(BUNDLE_EXTENSION)));
        let project_path = if is_bundle_dir {
            norm.join(BUNDLE_PROJECT_FILE)
        } else {
            norm
        };
        let bytes = self.read_bounded(&project_path, MAX_PROJECT_BYTES)?;
        let project = parse_project_json(&bytes)?;
        Ok((project, project_path))
    }
    fn bundle_project(
        &self,
        project: &Project,
        asset_base: &Path,
        library: &SampleLibrary,
        resolved_samplers: &BTreeMap<NodeId, PathBuf>,
        target_dir: &Path,
    ) -> Result<(Project, GraphBundleReport)> {
        project.validate()?;
        let bundle_dir = self.canonicalize(target_dir)?;
        self.create_dir_all(&bundle_dir)?;
        let samples_dir = bundle_dir.join("samples");
        let mut bundled = project.clone();
        let mut used_names = BTreeSet::new();
        let mut copied_by_src: BTreeMap<PathBuf, String> = BTreeMap::new();
        let mut missing_samples = Vec::new();
        let mut samples_copied = 0usize;

        for (&nid, node) in project.graph.nodes() {
            let NodeBody::Sampler(sm) = &node.body else {
                continue;
            };
            let Some(locator) = sm.path.as_deref() else {
                continue;
            };
            let resolved = resolved_samplers
                .get(&nid)
                .filter(|p| self.is_file(p))
                .cloned()
                .or_else(|| library.resolve_path_with(locator, |p| self.is_file(p)))
                .or_else(|| {
                    let joined = asset_base.join(locator);
                    self.is_file(&joined).then_some(joined)
                })
                .or_else(|| {
                    let direct = Path::new(locator);
                    self.is_file(direct).then(|| direct.to_path_buf())
                });
            let Some(src) = resolved.and_then(|p| self.canonicalize(&p).ok()) else {
                missing_samples.push(locator.to_string());
                continue;
            };
            let dest_name = if let Some(existing) = copied_by_src.get(&src) {
                existing.clone()
            } else {
                self.create_dir_all(&samples_dir)?;
                let name = unique_virtual_sample_name(&src, &mut used_names);
                let dst = samples_dir.join(&name);
                if dst != src {
                    let payload = self.read_bounded(&src, MAX_SAMPLE_FILE_BYTES)?;
                    self.write_atomic(&dst, MAX_SAMPLE_FILE_BYTES, &payload)?;
                    if let Some(sample) = self
                        .state
                        .read()
                        .expect("MemoryHostIo lock")
                        .samples
                        .get(&src)
                        .cloned()
                    {
                        self.insert_sample(&dst, sample);
                    }
                }
                samples_copied += 1;
                copied_by_src.insert(src, name.clone());
                name
            };
            if let Some(NodeBody::Sampler(sm_mut)) =
                bundled.graph.node_mut(nid).map(|n| &mut n.body)
            {
                sm_mut.path = Some(format!("./samples/{dest_name}"));
            }
        }

        let project_path = bundle_dir.join(BUNDLE_PROJECT_FILE);
        let project_bytes = serialize_project_json(&bundled)?;
        self.write_atomic(&project_path, MAX_PROJECT_BYTES, &project_bytes)?;
        Ok((
            bundled,
            GraphBundleReport {
                bundle_dir,
                project_path,
                samples_dir,
                samples_copied,
                missing_samples,
            },
        ))
    }
    fn save_portable_bundle(
        &self,
        project: &Project,
        library: &SampleLibrary,
        target_dir: &Path,
    ) -> Result<GraphBundleReport> {
        let asset_base = library
            .project_directory()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.state.read().expect("MemoryHostIo lock").cwd.clone());
        self.bundle_project(project, &asset_base, library, &BTreeMap::new(), target_dir)
            .map(|(_, report)| report)
    }
    fn import_external(&self, path: &Path) -> Result<Project> {
        self.import_external_with_context(path, &[], &UserConfig::default())
            .map(|(proj, _)| proj)
    }
    fn import_external_with_context(
        &self,
        path: &Path,
        extra_dirs: &[PathBuf],
        config: &UserConfig,
    ) -> Result<(Project, Option<String>)> {
        let norm = self.canonicalize(path)?;
        if let Some(fixture) = self
            .state
            .read()
            .expect("MemoryHostIo lock")
            .external_fixtures
            .get(&norm)
            .cloned()
        {
            return Ok((fixture, None));
        }
        let _ = (extra_dirs, config);
        if self.is_file(&norm) {
            bail!(
                "External song format importers are not enabled in this standalone build for {}",
                path.display()
            );
        }
        bail!("Virtual external fixture not found: {}", path.display())
    }
}

fn unique_virtual_sample_name(src: &Path, used: &mut BTreeSet<String>) -> String {
    let raw = src
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("sample.wav");
    let mut clean: String = raw
        .chars()
        .filter_map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                Some(ch)
            } else if ch.is_whitespace() {
                Some('_')
            } else {
                None
            }
        })
        .collect();
    if clean.is_empty() || clean.starts_with('.') {
        clean = format!("sample_{clean}");
    }
    if used.insert(clean.clone()) {
        return clean;
    }
    let stem = Path::new(&clean)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("sample");
    let ext = Path::new(&clean)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("wav");
    for n in 2..10_000 {
        let candidate = format!("{stem}_{n}.{ext}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    clean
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
