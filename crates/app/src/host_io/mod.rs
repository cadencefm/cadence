//! Narrow host I/O contract (`HostIo`) and default OS adapter (`CoreHostIo`)
//! delegating bundle, project, preset, filter-groove, and external import operations
//! to `cadence_core` and optional host importers.

pub mod memory;

pub use crate::presets::factory_subgraph_presets;
pub use cadence_core::bundle::{
    BundleReport, BundleReport as GraphBundleReport, BUNDLE_EXTENSION, BUNDLE_PROJECT_FILE,
};
pub use memory::MemoryHostIo;

use crate::presets::merge_factory_subgraph_presets;
use anyhow::Result;
use cadence_core::bundle::{bundle_graph_project, export_bundle, load_bundle};
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::{
    is_filter_groove_bank_path, FilterGrooveCatalog, MAX_FILTER_GROOVES_BYTES,
};
use cadence_core::graph::{
    load_project, parse_preset_json, NodeId, Project, SubgraphPreset, MAX_SUBGRAPH_PRESET_BYTES,
};
use cadence_core::runtime::AudioInventory;
use cadence_core::sampler::{load_sample_file, SampleData, SampleLibrary};
use cadence_core::store::{self, DirEntryInfo, SessionDir};
use cadence_core::take::{Take, MAX_TAKE_BYTES};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Maximum discovered presets scanned per directory refresh.
const MAX_DISCOVERED_PRESETS: usize = 512;
/// Maximum discovered `.take.jsonl` recordings scanned per refresh.
const MAX_DISCOVERED_TAKES: usize = 128;

/// Origin scope root for discovered presets and samples in `FilterList` sheets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AssetRootKind {
    Project,
    Factory,
    User,
}

impl AssetRootKind {
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Project => "Project",
            Self::Factory => "Factory",
            Self::User => "User",
        }
    }
}

/// Discovered sample catalog entry for the Sample & Preset Browser Sheet (`g -> s`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleCatalogEntry {
    pub name: String,
    pub label: String,
    pub root: AssetRootKind,
    pub path: PathBuf,
}

/// Discovered sub-graph preset entry for the Sample & Preset Browser Sheet (`g -> s`).
#[derive(Clone, Debug, PartialEq)]
pub struct SubgraphPresetEntry {
    pub name: String,
    pub category: String,
    pub root: AssetRootKind,
    pub path: PathBuf,
    pub preset: SubgraphPreset,
}

/// Discovered `.take.jsonl` session recording entry for the Take Journal Sheet (`g -> t`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakeCatalogEntry {
    pub name: String,
    pub title: String,
    pub path: PathBuf,
    pub event_count: usize,
    pub start_step: u64,
    pub end_step: u64,
    pub duration_steps: u64,
    pub bars: u64,
    pub bpm_tenths: u32,
    pub file_bytes: u64,
    pub event_highlights: Vec<String>,
}

impl TakeCatalogEntry {
    /// Summarize a validated [`Take`] into a catalog entry for the Take Journal Sheet.
    pub fn from_take(path: PathBuf, take: &Take, file_bytes: u64) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "take.jsonl".into());
        let event_highlights = take
            .events
            .iter()
            .take(8)
            .map(|ev| format!("step {:>4} · {}", ev.at, ev.label))
            .collect();
        Self {
            name,
            title: take.header.title.clone(),
            path,
            event_count: take.events.len(),
            start_step: take.header.start_step,
            end_step: take.end_step,
            duration_steps: take.steps(),
            bars: take.bars(),
            bpm_tenths: (take.header.project.meta.bpm * 10.0).round().max(0.0) as u32,
            file_bytes,
            event_highlights,
        }
    }
}

/// Narrow host I/O trait injected into [`crate::App`].
pub trait HostIo: Send + Sync {
    fn current_dir(&self) -> Result<PathBuf>;
    fn home_dir(&self) -> Option<PathBuf>;
    fn exists(&self, path: &Path) -> bool;
    fn is_dir(&self, path: &Path) -> bool;
    fn is_file(&self, path: &Path) -> bool;
    fn file_len(&self, path: &Path) -> Result<u64>;
    fn canonicalize(&self, path: &Path) -> Result<PathBuf>;
    fn read_dir(&self, path: &Path) -> Result<Vec<DirEntryInfo>>;
    fn read_bounded(&self, path: &Path, max_bytes: u64) -> Result<Vec<u8>>;
    fn write_atomic(&self, path: &Path, max_bytes: u64, payload: &[u8]) -> Result<()>;
    fn create_dir_all(&self, path: &Path) -> Result<()>;
    fn remove_file(&self, path: &Path) -> Result<()>;

    fn config_path(&self) -> PathBuf;
    fn save_user_config(&self, config: &UserConfig) -> Result<PathBuf>;
    fn audio_inventory(&self) -> AudioInventory;
    fn midi_input_ports(&self) -> Vec<String> {
        Vec::new()
    }
    fn midi_output_ports(&self) -> Vec<String> {
        Vec::new()
    }

    fn discover_samples(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> SampleLibrary;

    fn discover_sample_entries(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> Vec<SampleCatalogEntry>;

    fn discover_subgraph_presets(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> Vec<SubgraphPresetEntry>;

    fn discover_filter_grooves(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> FilterGrooveCatalog {
        discover_filter_grooves_via_io(self, extra_dirs, project_path, config)
    }

    /// Discover `.take.jsonl` session recordings for the Take Journal Sheet (`g -> t`).
    fn discover_takes(&self, project_path: Option<&Path>) -> Vec<TakeCatalogEntry> {
        discover_takes_via_io(self, project_path)
    }

    /// Load and validate a `.take.jsonl` recording via bounded reads.
    fn load_take(&self, path: &Path) -> Result<Take> {
        let bytes = self.read_bounded(path, MAX_TAKE_BYTES)?;
        Take::from_jsonl_bytes(&bytes, true)
    }

    fn load_sample_file(&self, path: &Path, label: Option<String>) -> Result<Arc<SampleData>>;

    /// Load either a standalone `.cadence`/`.json` project document or a `.cadpkg` bundle
    /// directory, returning the validated [`Project`] and its canonical `project.json` path.
    fn load_project_or_bundle(&self, path: &Path) -> Result<(Project, PathBuf)>;

    /// Package `project` and all referenced `NodeBody::Sampler` files into `<target_dir>/samples/`
    /// and `<target_dir>/project.json`, returning both the rewritten [`Project`] and [`GraphBundleReport`].
    fn bundle_project(
        &self,
        project: &Project,
        asset_base: &Path,
        library: &SampleLibrary,
        resolved_samplers: &BTreeMap<NodeId, PathBuf>,
        target_dir: &Path,
    ) -> Result<(Project, GraphBundleReport)>;

    fn save_portable_bundle(
        &self,
        project: &Project,
        library: &SampleLibrary,
        target_dir: &Path,
    ) -> Result<GraphBundleReport> {
        let asset_base = library
            .project_directory()
            .map(Path::to_path_buf)
            .or_else(|| self.current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        export_bundle(project, &asset_base, library, target_dir)
    }

    fn import_external(&self, path: &Path) -> Result<Project> {
        anyhow::bail!(
            "External song format importers are not enabled in this standalone build for {}",
            path.display()
        )
    }

    fn import_external_with_context(
        &self,
        path: &Path,
        extra_dirs: &[PathBuf],
        config: &UserConfig,
    ) -> Result<(Project, Option<String>)> {
        let _ = (extra_dirs, config);
        self.import_external(path).map(|proj| (proj, None))
    }
}

/// True when `path` has a `.json` or `.cadpreset` extension and is not a `filter_grooves.json` bank.
pub fn is_subgraph_preset_file(path: &Path) -> bool {
    if is_filter_groove_bank_path(path) {
        return false;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("json") || ext.eq_ignore_ascii_case("cadpreset")
        })
}

pub(crate) fn scan_preset_dir(
    io: &dyn HostIo,
    dir: &Path,
    root: AssetRootKind,
    visited_dirs: &mut BTreeSet<PathBuf>,
    out: &mut Vec<SubgraphPresetEntry>,
) {
    if !io.is_dir(dir) || out.len() >= MAX_DISCOVERED_PRESETS {
        return;
    }
    let canon = io.canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !visited_dirs.insert(canon) {
        return;
    }
    let Ok(mut entries) = io.read_dir(dir) else {
        return;
    };
    entries.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    for entry in entries {
        if out.len() >= MAX_DISCOVERED_PRESETS {
            break;
        }
        if entry.is_dir {
            scan_preset_dir(io, &entry.path, root, visited_dirs, out);
        } else if entry.is_file && is_subgraph_preset_file(&entry.path) {
            if let Ok(bytes) = io.read_bounded(&entry.path, MAX_SUBGRAPH_PRESET_BYTES) {
                if let Ok(preset) = parse_preset_json(&bytes) {
                    out.push(SubgraphPresetEntry {
                        name: preset.name.clone(),
                        category: preset.category.clone().unwrap_or_else(|| "Subgraph".into()),
                        root,
                        path: entry.path,
                        preset,
                    });
                }
            }
        }
    }
}

pub(crate) fn preset_search_roots(
    extra_dirs: &[PathBuf],
    project_path: Option<&Path>,
    config: &UserConfig,
    expand_home: bool,
) -> Vec<(AssetRootKind, PathBuf)> {
    let mut roots = Vec::new();
    if let Some(proj_dir) = project_path.and_then(|p| if p.is_dir() { Some(p) } else { p.parent() })
    {
        roots.push((AssetRootKind::Project, proj_dir.join("presets")));
    }
    for dir in extra_dirs {
        roots.push((AssetRootKind::Factory, dir.clone()));
    }
    for raw in &config.preset_dirs {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let dir = if expand_home {
                store::expand_tilde(trimmed)
            } else {
                PathBuf::from(trimmed)
            };
            roots.push((AssetRootKind::User, dir));
        }
    }
    if expand_home {
        if let Some(cfg_dir) = UserConfig::default_config_dir() {
            roots.push((AssetRootKind::User, cfg_dir.join("presets")));
        }
        for dir in UserConfig::builtin_preset_roots() {
            roots.push((AssetRootKind::Factory, dir));
        }
    }
    roots
}

pub(crate) fn discover_filter_grooves_via_io<H: HostIo + ?Sized>(
    io: &H,
    extra_dirs: &[PathBuf],
    project_path: Option<&Path>,
    config: &UserConfig,
) -> FilterGrooveCatalog {
    for (_, root) in preset_search_roots(extra_dirs, project_path, config, false) {
        let canonical = root.join("filter_grooves.json");
        if io.is_file(&canonical) {
            if let Ok(bytes) = io.read_bounded(&canonical, MAX_FILTER_GROOVES_BYTES) {
                if let Ok(cat) = FilterGrooveCatalog::parse_bytes(&bytes) {
                    return cat.with_source_path(canonical);
                }
            }
        }
        if let Ok(mut entries) = io.read_dir(&root) {
            entries.sort_by(|a, b| a.path.cmp(&b.path));
            for entry in entries {
                if entry.is_dir || !is_filter_groove_bank_path(&entry.path) {
                    continue;
                }
                if let Ok(bytes) = io.read_bounded(&entry.path, MAX_FILTER_GROOVES_BYTES) {
                    if let Ok(cat) = FilterGrooveCatalog::parse_bytes(&bytes) {
                        return cat.with_source_path(entry.path);
                    }
                }
            }
        }
    }
    FilterGrooveCatalog::empty()
}

pub(crate) fn discover_takes_via_io<H: HostIo + ?Sized>(
    io: &H,
    project_path: Option<&Path>,
) -> Vec<TakeCatalogEntry> {
    let mut dirs = Vec::new();
    if let Some(proj) = project_path {
        if let Ok(sess) = SessionDir::for_project(proj) {
            dirs.push(sess.takes_dir());
        }
        let base = if io.is_dir(proj) {
            Some(proj)
        } else {
            proj.parent()
        };
        if let Some(dir) = base {
            dirs.push(dir.join("takes"));
        }
    }
    if let Ok(cwd) = io.current_dir() {
        dirs.push(cwd.join("takes"));
    }

    let mut visited_dirs = BTreeSet::new();
    let mut seen_files = BTreeSet::new();
    let mut entries = Vec::new();

    for dir in dirs {
        if !io.is_dir(&dir) || entries.len() >= MAX_DISCOVERED_TAKES {
            continue;
        }
        let canon = io.canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if !visited_dirs.insert(canon) {
            continue;
        }
        let Ok(mut list) = io.read_dir(&dir) else {
            continue;
        };
        // Sort newest filename first (timestamps in `take-<ms>-...take.jsonl`).
        list.sort_by(|a, b| b.file_name.cmp(&a.file_name));
        for item in list {
            if entries.len() >= MAX_DISCOVERED_TAKES {
                break;
            }
            if !item.is_file || !item.file_name.ends_with(".take.jsonl") {
                continue;
            }
            let file_key = io
                .canonicalize(&item.path)
                .unwrap_or_else(|_| item.path.clone());
            if !seen_files.insert(file_key) {
                continue;
            }
            if let Ok(bytes) = io.read_bounded(&item.path, MAX_TAKE_BYTES) {
                if let Ok(take) = Take::from_jsonl_bytes(&bytes, true) {
                    entries.push(TakeCatalogEntry::from_take(
                        item.path,
                        &take,
                        bytes.len() as u64,
                    ));
                }
            }
        }
    }
    entries
}

/// Default OS-backed [`HostIo`] delegating to `cadence_core` and `cadence_formats` SPOTs.
#[derive(Clone, Copy, Debug, Default)]
pub struct CoreHostIo;

impl HostIo for CoreHostIo {
    fn current_dir(&self) -> Result<PathBuf> {
        store::current_dir()
    }
    fn home_dir(&self) -> Option<PathBuf> {
        store::home_dir()
    }
    fn exists(&self, path: &Path) -> bool {
        store::path_exists(path)
    }
    fn is_dir(&self, path: &Path) -> bool {
        store::is_dir(path)
    }
    fn is_file(&self, path: &Path) -> bool {
        store::is_file(path)
    }
    fn file_len(&self, path: &Path) -> Result<u64> {
        store::file_len(path)
    }
    fn canonicalize(&self, path: &Path) -> Result<PathBuf> {
        store::canonicalize(path)
    }
    fn read_dir(&self, path: &Path) -> Result<Vec<DirEntryInfo>> {
        store::read_dir_entries(path)
    }
    fn read_bounded(&self, path: &Path, max_bytes: u64) -> Result<Vec<u8>> {
        store::read_bounded(path, max_bytes)
    }
    fn write_atomic(&self, path: &Path, max_bytes: u64, payload: &[u8]) -> Result<()> {
        store::write_atomic_bytes(path, max_bytes, payload)
    }
    fn create_dir_all(&self, path: &Path) -> Result<()> {
        store::create_dir_all(path)
    }
    fn remove_file(&self, path: &Path) -> Result<()> {
        store::remove_file(path)
    }
    fn config_path(&self) -> PathBuf {
        UserConfig::default_path()
    }
    fn save_user_config(&self, config: &UserConfig) -> Result<PathBuf> {
        config.save_default()
    }
    fn audio_inventory(&self) -> AudioInventory {
        AudioInventory::default()
    }
    fn discover_samples(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> SampleLibrary {
        SampleLibrary::discover_with_config(extra_dirs, project_path, config)
    }
    fn discover_sample_entries(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> Vec<SampleCatalogEntry> {
        let lib = self.discover_samples(extra_dirs, project_path, config);
        lib.visible_entries()
            .map(|(_, entry)| {
                let root = if project_path
                    .and_then(Path::parent)
                    .is_some_and(|pd| entry.path.starts_with(pd))
                {
                    AssetRootKind::Project
                } else {
                    AssetRootKind::User
                };
                SampleCatalogEntry {
                    name: entry.name.clone(),
                    label: entry.label.clone(),
                    root,
                    path: entry.path.clone(),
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
        let mut out = Vec::new();
        let mut visited_dirs = BTreeSet::new();
        for (root_kind, dir) in preset_search_roots(extra_dirs, project_path, config, true) {
            scan_preset_dir(self, &dir, root_kind, &mut visited_dirs, &mut out);
        }
        merge_factory_subgraph_presets(&mut out);
        out
    }
    fn discover_filter_grooves(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> FilterGrooveCatalog {
        let roots: Vec<PathBuf> = preset_search_roots(extra_dirs, project_path, config, true)
            .into_iter()
            .map(|(_, dir)| dir)
            .collect();
        FilterGrooveCatalog::load_from_roots(&roots)
    }
    fn load_sample_file(&self, path: &Path, label: Option<String>) -> Result<Arc<SampleData>> {
        load_sample_file(path, label)
    }
    fn load_project_or_bundle(&self, path: &Path) -> Result<(Project, PathBuf)> {
        let is_bundle_target = self.is_dir(path)
            || path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case(BUNDLE_EXTENSION))
            || path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n == BUNDLE_PROJECT_FILE);
        if is_bundle_target {
            let (project, bundle_dir) = load_bundle(path)?;
            Ok((project, bundle_dir.join(BUNDLE_PROJECT_FILE)))
        } else {
            let project = load_project(path)?;
            Ok((project, path.to_path_buf()))
        }
    }
    fn bundle_project(
        &self,
        project: &Project,
        asset_base: &Path,
        library: &SampleLibrary,
        resolved_samplers: &BTreeMap<NodeId, PathBuf>,
        target_dir: &Path,
    ) -> Result<(Project, GraphBundleReport)> {
        bundle_graph_project(project, asset_base, library, resolved_samplers, target_dir)
    }
    #[cfg(feature = "rbs")]
    fn import_external(&self, path: &Path) -> Result<Project> {
        let imported = cadence_formats::import_file(path)?;
        Ok(imported.project)
    }
    #[cfg(feature = "rbs")]
    fn import_external_with_context(
        &self,
        path: &Path,
        extra_dirs: &[PathBuf],
        config: &UserConfig,
    ) -> Result<(Project, Option<String>)> {
        let roots: Vec<PathBuf> = preset_search_roots(extra_dirs, path.parent(), config, true)
            .into_iter()
            .map(|(_, dir)| dir)
            .collect();
        let catalog = cadence_formats::SubgraphPresetCatalog::discover(&roots);
        let imported = cadence_formats::import_file_with_presets(path, &catalog)?;
        let note = if imported.notices.is_empty() {
            Some(imported.status_line)
        } else {
            Some(format!(
                "{} ({})",
                imported.status_line,
                imported.notices.join("; ")
            ))
        };
        Ok((imported.project, note))
    }
}
