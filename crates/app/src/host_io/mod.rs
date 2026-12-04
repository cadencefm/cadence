//! Narrow host I/O contract (`HostIo`) and default OS adapter (`CoreHostIo`)
//! delegating bundle, project, preset, filter-groove, and external import operations
//! to `cadence_core` and optional host importers.

pub mod memory;

pub use cadence_core::bundle::{
    BundleReport, BundleReport as GraphBundleReport, BUNDLE_EXTENSION, BUNDLE_PROJECT_FILE,
};
pub use memory::MemoryHostIo;

use anyhow::Result;
use cadence_core::bundle::{bundle_graph_project, export_bundle, load_bundle};
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::{
    is_filter_groove_bank_path, FilterGrooveCatalog, MAX_FILTER_GROOVES_BYTES,
};
use cadence_core::graph::{
    load_project, parse_preset_json, BusSpec, CombineMode, EventRoute, GroupScope, InPort,
    NodeBody, NodeId, OutPort, ParamId, Project, ProjectGraph, SafeTag, SplitSpec, SubgraphPreset,
    WireCurve, WirePayload, MAX_SUBGRAPH_PRESET_BYTES,
};
use cadence_core::mixer::{ChorusPatch, ReverbPatch};
use cadence_core::rack::{
    DriveModule, EnvModule, FilterMode, FilterModule, LfoModule, LfoShape, NoiseColor, NoiseModule,
    PitchTracking, SamplerModule, VcaModule, VcoModule, Waveform,
};
use cadence_core::runtime::AudioInventory;
use cadence_core::sampler::{load_sample_file, SampleData, SampleLibrary};
use cadence_core::store::{self, DirEntryInfo, SessionDir};
use cadence_core::take::{Take, MAX_TAKE_BYTES};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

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
    ) -> Result<GraphBundleReport>;

    fn import_external(&self, path: &Path) -> Result<Project>;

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
    if !io.is_dir(dir) || out.len() >= 512 {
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
        if out.len() >= 512 {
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
        if !io.is_dir(&dir) || entries.len() >= 128 {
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
            if entries.len() >= 128 {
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
        self.import_external_with_context(path, &[], &UserConfig::load_default())
            .map(|(proj, _)| proj)
    }
    fn import_external_with_context(
        &self,
        path: &Path,
        extra_dirs: &[PathBuf],
        config: &UserConfig,
    ) -> Result<(Project, Option<String>)> {
        let _ = (extra_dirs, config);
        anyhow::bail!(
            "External song format importers are not enabled in this standalone build for {}",
            path.display()
        )
    }
}

/// Deterministic built-in synthetic Factory Sub-Graph Presets (`AssetRootKind::Factory`).
///
/// Zero external filesystem or sample dependencies: every preset validates, serializes,
/// and compiles cleanly for immediate live preview in the Browser (`g -> s`).
pub fn factory_subgraph_presets() -> Vec<SubgraphPresetEntry> {
    static FACTORY_PRESETS: OnceLock<Vec<SubgraphPresetEntry>> = OnceLock::new();
    FACTORY_PRESETS
        .get_or_init(|| {
            vec![
                build_factory_synth_voice(),
                build_factory_sampler_voice(),
                build_factory_drum_kit(),
                build_factory_acid_line(),
                build_factory_pad_texture(),
            ]
        })
        .clone()
}

/// Merge built-in [`factory_subgraph_presets`] into a discovered preset catalog,
/// preserving Project/User overrides when a preset with the same name already exists.
pub(crate) fn merge_factory_subgraph_presets(out: &mut Vec<SubgraphPresetEntry>) {
    let existing_names: BTreeSet<String> = out
        .iter()
        .map(|entry| entry.name.to_ascii_lowercase())
        .collect();
    for entry in factory_subgraph_presets() {
        if !existing_names.contains(&entry.name.to_ascii_lowercase()) {
            out.push(entry);
        }
    }
}

fn mod_wire(amount: f32) -> WirePayload {
    WirePayload::Signal {
        mode: CombineMode::Add,
        amount,
        range: None,
        curve: WireCurve::Linear,
    }
}

fn build_factory_synth_voice() -> SubgraphPresetEntry {
    let mut g = ProjectGraph::new();
    let vco = g
        .insert_node(
            "Synth VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                unison_voices: 3,
                unison_detune_cents: 10.0,
                unison_width: 0.65,
                level: 0.72,
                ..VcoModule::default()
            }),
        )
        .expect("factory synth vco");
    let flt = g
        .insert_node(
            "Synth Filter",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::LowPass,
                cutoff_hz: 1_800.0,
                resonance: 0.25,
                drive: 0.10,
                ..FilterModule::default()
            }),
        )
        .expect("factory synth filter");
    let env = g
        .insert_node(
            "Synth Env",
            NodeBody::Env(EnvModule {
                attack_ms: 6.0,
                decay_ms: 240.0,
                sustain: 0.65,
                release_ms: 220.0,
                ..EnvModule::default()
            }),
        )
        .expect("factory synth env");
    let vca = g
        .insert_node("Synth VCA", NodeBody::Vca(VcaModule::default()))
        .expect("factory synth vca");

    g.connect_wire(
        (vco, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("vco -> flt");
    g.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("flt -> vca");
    g.connect_wire(
        (env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("env -> vca");
    g.connect_wire(
        (env, OutPort::Out),
        (flt, InPort::Param(ParamId(1))),
        mod_wire(0.30),
    )
    .expect("env -> cutoff");

    let members = BTreeSet::from([vco, flt, env, vca]);
    let gid = g
        .create_group("Synth Voice", GroupScope::poly_default(), members.clone())
        .expect("factory synth group");
    g.group_mut(gid).expect("group").folded = true;
    g.pin_group_macro(gid, Some(SafeTag::C), "Cutoff", flt, ParamId(1))
        .expect("pin cutoff");
    g.pin_group_macro(gid, Some(SafeTag::R), "Resonance", flt, ParamId(2))
        .expect("pin res");
    g.pin_group_macro(gid, Some(SafeTag::D), "Decay", env, ParamId(3))
        .expect("pin decay");

    let mut preset = SubgraphPreset::extract(&g, "Synth Voice", Some("Synth".into()), &members)
        .expect("extract Synth Voice");
    preset.entry_port = Some((vco, InPort::PitchCv));
    preset.exit_port = Some((vca, OutPort::Out));
    preset.validate().expect("validate Synth Voice");

    SubgraphPresetEntry {
        name: "Synth Voice".into(),
        category: "Synth".into(),
        root: AssetRootKind::Factory,
        path: PathBuf::from("factory/synth-voice.cadpreset"),
        preset,
    }
}

fn build_factory_sampler_voice() -> SubgraphPresetEntry {
    let mut g = ProjectGraph::new();
    let smp = g
        .insert_node(
            "Sampler",
            NodeBody::Sampler(SamplerModule {
                path: None,
                root_midi: 60,
                one_shot: false,
                ..SamplerModule::default()
            }),
        )
        .expect("factory sampler");
    let flt = g
        .insert_node(
            "Tone Filter",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::LowPass,
                cutoff_hz: 6_500.0,
                resonance: 0.14,
                ..FilterModule::default()
            }),
        )
        .expect("factory sampler filter");
    let env = g
        .insert_node(
            "Amp Env",
            NodeBody::Env(EnvModule {
                attack_ms: 2.0,
                decay_ms: 300.0,
                sustain: 0.85,
                release_ms: 160.0,
                ..EnvModule::default()
            }),
        )
        .expect("factory sampler env");
    let vca = g
        .insert_node("Amp VCA", NodeBody::Vca(VcaModule::default()))
        .expect("factory sampler vca");

    g.connect_wire(
        (smp, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("smp -> flt");
    g.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("flt -> vca");
    g.connect_wire(
        (env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("env -> vca");

    let members = BTreeSet::from([smp, flt, env, vca]);
    let gid = g
        .create_group("Sampler Voice", GroupScope::poly_default(), members.clone())
        .expect("factory sampler group");
    g.group_mut(gid).expect("group").folded = true;
    g.pin_group_macro(gid, Some(SafeTag::C), "Cutoff", flt, ParamId(1))
        .expect("pin cutoff");
    g.pin_group_macro(gid, Some(SafeTag::R), "Release", env, ParamId(5))
        .expect("pin release");
    g.pin_group_macro(gid, Some(SafeTag::V), "Level", smp, ParamId(10))
        .expect("pin level");

    let mut preset = SubgraphPreset::extract(&g, "Sampler Voice", Some("Sampler".into()), &members)
        .expect("extract Sampler Voice");
    preset.entry_port = Some((smp, InPort::Events));
    preset.exit_port = Some((vca, OutPort::Out));
    preset.validate().expect("validate Sampler Voice");

    SubgraphPresetEntry {
        name: "Sampler Voice".into(),
        category: "Sampler".into(),
        root: AssetRootKind::Factory,
        path: PathBuf::from("factory/sampler-voice.cadpreset"),
        preset,
    }
}

fn build_factory_drum_kit() -> SubgraphPresetEntry {
    let mut g = ProjectGraph::new();
    let split = g
        .insert_node("Kit Split", NodeBody::Split(SplitSpec::default()))
        .expect("kit split");
    let kit_bus = g
        .insert_node("Kit Bus", NodeBody::Bus(BusSpec::group()))
        .expect("kit bus");

    // Pad 36 (C2): synthetic sine kick.
    let k_vco = g
        .insert_node(
            "Kick Osc",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Sine,
                pitch_tracking: PitchTracking::Fixed,
                fixed_hz: 52.0,
                level: 0.90,
                ..VcoModule::default()
            }),
        )
        .expect("kick vco");
    let k_env = g
        .insert_node(
            "Kick Env",
            NodeBody::Env(EnvModule {
                attack_ms: 1.0,
                decay_ms: 190.0,
                sustain: 0.0,
                release_ms: 35.0,
                ..EnvModule::default()
            }),
        )
        .expect("kick env");
    let k_vca = g
        .insert_node("Kick VCA", NodeBody::Vca(VcaModule::default()))
        .expect("kick vca");
    g.connect_wire(
        (split, OutPort::Out),
        (k_vco, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(36)),
    )
    .expect("split -> kick vco");
    g.connect_wire(
        (split, OutPort::Out),
        (k_env, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(36)),
    )
    .expect("split -> kick env");
    g.connect_wire(
        (k_vco, OutPort::Out),
        (k_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("kick vco -> vca");
    g.connect_wire(
        (k_env, OutPort::Out),
        (k_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("kick env -> vca");
    g.connect_wire(
        (k_vca, OutPort::Out),
        (kit_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("kick vca -> bus");

    // Pad 38 (D2): filtered noise snare.
    let s_noise = g
        .insert_node(
            "Snare Noise",
            NodeBody::Noise(NoiseModule {
                color: NoiseColor::White,
                highpass_hz: 420.0,
                lowpass_hz: 9_000.0,
                level: 0.70,
            }),
        )
        .expect("snare noise");
    let s_flt = g
        .insert_node(
            "Snare Filter",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::BandPass,
                cutoff_hz: 1_800.0,
                resonance: 0.22,
                ..FilterModule::default()
            }),
        )
        .expect("snare flt");
    let s_env = g
        .insert_node(
            "Snare Env",
            NodeBody::Env(EnvModule {
                attack_ms: 1.0,
                decay_ms: 135.0,
                sustain: 0.0,
                release_ms: 30.0,
                ..EnvModule::default()
            }),
        )
        .expect("snare env");
    let s_vca = g
        .insert_node("Snare VCA", NodeBody::Vca(VcaModule::default()))
        .expect("snare vca");
    g.connect_wire(
        (split, OutPort::Out),
        (s_env, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(38)),
    )
    .expect("split -> snare env");
    g.connect_wire(
        (s_noise, OutPort::Out),
        (s_flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("snare noise -> flt");
    g.connect_wire(
        (s_flt, OutPort::Out),
        (s_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("snare flt -> vca");
    g.connect_wire(
        (s_env, OutPort::Out),
        (s_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("snare env -> vca");
    g.connect_wire(
        (s_vca, OutPort::Out),
        (kit_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("snare vca -> bus");

    // Pad 42 (F#2): crisp high-passed hat.
    let h_noise = g
        .insert_node(
            "Hat Noise",
            NodeBody::Noise(NoiseModule {
                color: NoiseColor::White,
                highpass_hz: 6_400.0,
                lowpass_hz: 16_000.0,
                level: 0.55,
            }),
        )
        .expect("hat noise");
    let h_env = g
        .insert_node(
            "Hat Env",
            NodeBody::Env(EnvModule {
                attack_ms: 0.5,
                decay_ms: 48.0,
                sustain: 0.0,
                release_ms: 15.0,
                ..EnvModule::default()
            }),
        )
        .expect("hat env");
    let h_vca = g
        .insert_node("Hat VCA", NodeBody::Vca(VcaModule::default()))
        .expect("hat vca");
    g.connect_wire(
        (split, OutPort::Out),
        (h_env, InPort::Events),
        WirePayload::Events(EventRoute::single_pad(42)),
    )
    .expect("split -> hat env");
    g.connect_wire(
        (h_noise, OutPort::Out),
        (h_vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("hat noise -> vca");
    g.connect_wire(
        (h_env, OutPort::Out),
        (h_vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("hat env -> vca");
    g.connect_wire(
        (h_vca, OutPort::Out),
        (kit_bus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("hat vca -> bus");

    let members = BTreeSet::from([
        split, kit_bus, k_vco, k_env, k_vca, s_noise, s_flt, s_env, s_vca, h_noise, h_env, h_vca,
    ]);
    let gid = g
        .create_group("Drum Kit", GroupScope::Visual, members.clone())
        .expect("factory drum kit group");
    g.group_mut(gid).expect("group").folded = true;
    g.pin_group_macro(gid, Some(SafeTag::D), "Kick Decay", k_env, ParamId(3))
        .expect("pin kick decay");
    g.pin_group_macro(gid, Some(SafeTag::S), "Snare Tone", s_flt, ParamId(1))
        .expect("pin snare tone");
    g.pin_group_macro(gid, Some(SafeTag::T), "Hat Decay", h_env, ParamId(3))
        .expect("pin hat decay");

    let mut preset = SubgraphPreset::extract(&g, "Drum Kit", Some("Kit".into()), &members)
        .expect("extract Drum Kit");
    preset.entry_port = Some((split, InPort::Events));
    preset.exit_port = Some((kit_bus, OutPort::Out));
    preset.validate().expect("validate Drum Kit");

    SubgraphPresetEntry {
        name: "Drum Kit".into(),
        category: "Kit".into(),
        root: AssetRootKind::Factory,
        path: PathBuf::from("factory/drum-kit.cadpreset"),
        preset,
    }
}

fn build_factory_acid_line() -> SubgraphPresetEntry {
    let mut g = ProjectGraph::new();
    let vco = g
        .insert_node(
            "Acid VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                level: 0.85,
                ..VcoModule::default()
            }),
        )
        .expect("acid vco");
    let flt = g
        .insert_node(
            "Acid Filter",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::AcidLowPass,
                cutoff_hz: 460.0,
                resonance: 0.62,
                drive: 0.25,
                vel_amount: 0.45,
                ..FilterModule::default()
            }),
        )
        .expect("acid filter");
    let env = g
        .insert_node(
            "Acid Env",
            NodeBody::Env(EnvModule {
                attack_ms: 2.0,
                decay_ms: 220.0,
                sustain: 0.05,
                release_ms: 90.0,
                ..EnvModule::default()
            }),
        )
        .expect("acid env");
    let vca = g
        .insert_node("Acid VCA", NodeBody::Vca(VcaModule::default()))
        .expect("acid vca");
    let drive = g
        .insert_node(
            "Acid Drive",
            NodeBody::Drive(DriveModule {
                drive: 0.35,
                tone_hz: 4_500.0,
                ..DriveModule::default()
            }),
        )
        .expect("acid drive");

    g.connect_wire(
        (vco, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("vco -> flt");
    g.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("flt -> vca");
    g.connect_wire(
        (vca, OutPort::Out),
        (drive, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("vca -> drive");
    g.connect_wire(
        (env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("env -> vca");
    g.connect_wire(
        (env, OutPort::Out),
        (flt, InPort::Param(ParamId(1))),
        mod_wire(0.55),
    )
    .expect("env -> acid cutoff");

    let members = BTreeSet::from([vco, flt, env, vca, drive]);
    let gid = g
        .create_group("Acid Line", GroupScope::Visual, members.clone())
        .expect("factory acid group");
    g.group_mut(gid).expect("group").folded = true;
    g.pin_group_macro(gid, Some(SafeTag::C), "Cutoff", flt, ParamId(1))
        .expect("pin cutoff");
    g.pin_group_macro(gid, Some(SafeTag::R), "Resonance", flt, ParamId(2))
        .expect("pin res");
    g.pin_group_macro(gid, Some(SafeTag::D), "Env Decay", env, ParamId(3))
        .expect("pin decay");
    g.pin_group_macro(gid, Some(SafeTag::G), "Drive", drive, ParamId(1))
        .expect("pin drive");

    let mut preset = SubgraphPreset::extract(&g, "Acid Line", Some("Bass".into()), &members)
        .expect("extract Acid Line");
    preset.entry_port = Some((vco, InPort::PitchCv));
    preset.exit_port = Some((drive, OutPort::Out));
    preset.validate().expect("validate Acid Line");

    SubgraphPresetEntry {
        name: "Acid Line".into(),
        category: "Bass".into(),
        root: AssetRootKind::Factory,
        path: PathBuf::from("factory/acid-line.cadpreset"),
        preset,
    }
}

fn build_factory_pad_texture() -> SubgraphPresetEntry {
    let mut g = ProjectGraph::new();
    let vco = g
        .insert_node(
            "Pad VCO",
            NodeBody::Vco(VcoModule {
                waveform: Waveform::Saw,
                unison_voices: 5,
                unison_detune_cents: 18.0,
                unison_width: 0.90,
                level: 0.62,
                ..VcoModule::default()
            }),
        )
        .expect("pad vco");
    let flt = g
        .insert_node(
            "Pad Filter",
            NodeBody::Filter(FilterModule {
                mode: FilterMode::LowPass,
                cutoff_hz: 1_200.0,
                resonance: 0.18,
                ..FilterModule::default()
            }),
        )
        .expect("pad filter");
    let env = g
        .insert_node(
            "Pad Env",
            NodeBody::Env(EnvModule {
                attack_ms: 480.0,
                decay_ms: 900.0,
                sustain: 0.80,
                release_ms: 1_400.0,
                ..EnvModule::default()
            }),
        )
        .expect("pad env");
    let lfo = g
        .insert_node(
            "Pad LFO",
            NodeBody::Lfo(LfoModule {
                shape: LfoShape::Sine,
                rate_hz: 0.25,
                sync: false,
                bipolar: true,
                ..LfoModule::default()
            }),
        )
        .expect("pad lfo");
    let vca = g
        .insert_node("Pad VCA", NodeBody::Vca(VcaModule::default()))
        .expect("pad vca");
    let chorus = g
        .insert_node(
            "Pad Chorus",
            NodeBody::Chorus(ChorusPatch {
                rate_hz: 0.42,
                depth: 0.55,
                width: 0.95,
                mix: 0.48,
            }),
        )
        .expect("pad chorus");
    let reverb = g
        .insert_node(
            "Pad Reverb",
            NodeBody::Reverb(ReverbPatch {
                size: 0.78,
                decay_seconds: 4.2,
                damping_hz: 4_800.0,
                predelay_ms: 18.0,
                mix: 0.42,
                width: 0.95,
            }),
        )
        .expect("pad reverb");

    g.connect_wire(
        (vco, OutPort::Out),
        (flt, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("vco -> flt");
    g.connect_wire(
        (flt, OutPort::Out),
        (vca, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("flt -> vca");
    g.connect_wire(
        (env, OutPort::Out),
        (vca, InPort::Cv),
        WirePayload::signal_default(),
    )
    .expect("env -> vca");
    g.connect_wire(
        (lfo, OutPort::Out),
        (flt, InPort::Param(ParamId(1))),
        mod_wire(0.18),
    )
    .expect("lfo -> pad cutoff");
    g.connect_wire(
        (vca, OutPort::Out),
        (chorus, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("vca -> chorus");
    g.connect_wire(
        (chorus, OutPort::Out),
        (reverb, InPort::AudioIn),
        WirePayload::signal_default(),
    )
    .expect("chorus -> reverb");

    let poly_members = BTreeSet::from([vco, flt, env, lfo, vca]);
    let gid = g
        .create_group("Pad Texture", GroupScope::poly_default(), poly_members)
        .expect("factory pad group");
    g.group_mut(gid).expect("group").folded = true;
    g.pin_group_macro(gid, Some(SafeTag::C), "Cutoff", flt, ParamId(1))
        .expect("pin cutoff");
    g.pin_group_macro(gid, Some(SafeTag::A), "Attack", env, ParamId(1))
        .expect("pin attack");
    g.pin_group_macro(gid, Some(SafeTag::R), "Release", env, ParamId(5))
        .expect("pin release");

    let all_members = BTreeSet::from([vco, flt, env, lfo, vca, chorus, reverb]);
    let mut preset = SubgraphPreset::extract(&g, "Pad Texture", Some("Pad".into()), &all_members)
        .expect("extract Pad Texture");
    preset.entry_port = Some((vco, InPort::PitchCv));
    preset.exit_port = Some((reverb, OutPort::Out));
    preset.validate().expect("validate Pad Texture");

    SubgraphPresetEntry {
        name: "Pad Texture".into(),
        category: "Pad".into(),
        root: AssetRootKind::Factory,
        path: PathBuf::from("factory/pad-texture.cadpreset"),
        preset,
    }
}
