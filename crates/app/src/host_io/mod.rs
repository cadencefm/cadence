//! Narrow host I/O contract (`HostIo`) and default OS adapter (`CoreHostIo`).

pub mod memory;

pub use memory::MemoryHostIo;

use anyhow::{bail, Result};
use cadence_core::config::UserConfig;
use cadence_core::graph::{
    parse_preset_json, serialize_project_json, NodeBody, Project, SubgraphPreset,
    MAX_PROJECT_BYTES, MAX_SUBGRAPH_PRESET_BYTES,
};
use cadence_core::runtime::AudioInventory;
use cadence_core::sampler::{load_sample_file, SampleData, SampleLibrary, MAX_SAMPLE_FILE_BYTES};
use cadence_core::store::{self, DirEntryInfo};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

/// Summary report returned when writing a self-contained portable graph bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphBundleReport {
    pub project_path: PathBuf,
    pub samples_dir: PathBuf,
    pub samples_copied: usize,
    pub missing_samples: Vec<String>,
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

    fn load_sample_file(&self, path: &Path, label: Option<String>) -> Result<Arc<SampleData>>;

    fn save_portable_bundle(
        &self,
        project: &Project,
        library: &SampleLibrary,
        target_dir: &Path,
    ) -> Result<GraphBundleReport>;

    fn import_rbs(&self, path: &Path) -> Result<Project>;
}

pub(crate) fn scan_preset_dir(
    io: &dyn HostIo,
    dir: &Path,
    root: AssetRootKind,
    out: &mut Vec<SubgraphPresetEntry>,
) {
    if !io.is_dir(dir) || out.len() >= 512 {
        return;
    }
    let Ok(mut entries) = io.read_dir(dir) else {
        return;
    };
    entries.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    for entry in entries {
        if out.len() >= 512 {
            break;
        }
        if entry.is_dir {
            scan_preset_dir(io, &entry.path, root, out);
        } else if entry.is_file && entry.file_name.ends_with(".json") {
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

pub(crate) fn portable_bundle_impl(
    io: &dyn HostIo,
    project: &Project,
    library: &SampleLibrary,
    target_dir: &Path,
) -> Result<GraphBundleReport> {
    project.validate()?;
    let dir = io
        .canonicalize(target_dir)
        .unwrap_or_else(|_| target_dir.to_path_buf());
    io.create_dir_all(&dir)?;
    let samples_dir = dir.join("samples");
    io.create_dir_all(&samples_dir)?;

    let mut relocated = project.clone();
    let mut samples_copied = 0_usize;
    let mut missing_samples = Vec::new();
    let mut copied_map: BTreeMap<PathBuf, String> = BTreeMap::new();

    for node in relocated.graph.nodes().keys().copied().collect::<Vec<_>>() {
        let Some(raw_path) = relocated.graph.node(node).and_then(|n| match &n.body {
            NodeBody::Sampler(sm) => sm.path.clone(),
            _ => None,
        }) else {
            continue;
        };
        let resolved = library
            .resolve_path_with(&raw_path, |p| io.is_file(p))
            .or_else(|| {
                let p = Path::new(&raw_path);
                io.is_file(p).then(|| p.to_path_buf())
            });
        let Some(src_path) = resolved else {
            missing_samples.push(raw_path);
            continue;
        };
        let rel_label = if let Some(existing) = copied_map.get(&src_path) {
            existing.clone()
        } else {
            let file_name = src_path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| format!("sample-{samples_copied}.wav"));
            let dst = samples_dir.join(&file_name);
            let bytes = io.read_bounded(&src_path, MAX_SAMPLE_FILE_BYTES)?;
            io.write_atomic(&dst, MAX_SAMPLE_FILE_BYTES, &bytes)?;
            samples_copied += 1;
            let rel = format!("samples/{file_name}");
            copied_map.insert(src_path, rel.clone());
            rel
        };
        if let Some(NodeBody::Sampler(sm)) = relocated.graph.node_mut(node).map(|n| &mut n.body) {
            sm.path = Some(rel_label);
        }
    }

    let project_bytes = serialize_project_json(&relocated)?;
    let project_path = dir.join("project.json");
    io.write_atomic(&project_path, MAX_PROJECT_BYTES, &project_bytes)?;
    Ok(GraphBundleReport {
        project_path,
        samples_dir,
        samples_copied,
        missing_samples,
    })
}

/// Default OS-backed [`HostIo`] delegating to `cadence_core::store` bounded helpers.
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
            scan_preset_dir(
                self,
                &store::expand_tilde(raw),
                AssetRootKind::User,
                &mut out,
            );
        }
        out
    }
    fn load_sample_file(&self, path: &Path, label: Option<String>) -> Result<Arc<SampleData>> {
        load_sample_file(path, label)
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
        bail!(
            "ReBirth .rbs importer is not wired in standalone CoreHostIo for {}",
            path.display()
        )
    }
}
