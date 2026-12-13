//! Catalog discovery, decoded sample readiness and waveform projections.
mod decoder;
pub(in crate::controller::dispatch) use decoder::ChosenSample;
mod library;
pub(crate) mod publication;
mod waveforms;
pub(crate) use decoder::{SampleIntent, SampleRequest};

use crate::{Document, HostIo, Id, Project};
use anyhow::{bail, ensure, Result};
use cadence_core::assets::{
    load_project_samples_with, SampleIssue, SampleLoadReport, ScheduleSampleLoadReport,
};
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::{
    CompiledFilterPattern, FilterEnvPreset, FilterGrooveCatalog, GrooveBankRef,
};
use cadence_core::presets::PresetCatalog;
use cadence_core::rack::{module_sample_key, ModuleKind, ModuleSampleKey, RackZone};
use cadence_core::runtime::SampleBank;
use cadence_core::sampler::{SampleData, SampleLibrary};
use cadence_core::score::ScoreWindow;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use waveforms::{Waveform, Waveforms};

/// Search roots supplied to a session. Explicit-only roots never acquire
/// configured or process-wide defaults when a browser refreshes.
pub enum SampleRoots {
    Configured(Vec<PathBuf>),
    Only(Vec<PathBuf>),
}

impl SampleRoots {
    pub(crate) fn discover(
        &self,
        io: &dyn HostIo,
        project: &Path,
        base: &Path,
        config: &UserConfig,
    ) -> SampleLibrary {
        match self {
            Self::Configured(extra) => {
                let rooted = rooted_project(base, project);
                io.discover_samples(extra, Some(&rooted), config)
            }
            Self::Only(dirs) => {
                let roots = dirs
                    .iter()
                    .filter(|dir| io.is_dir(dir))
                    .map(|dir| (None, dir.clone()))
                    .collect();
                SampleLibrary::from_virtual_roots_with(
                    roots,
                    base,
                    false,
                    &crate::host_io::SampleFolders(io),
                )
            }
        }
    }
}

/// A supplied catalog is fixed until an explicit rescan. Directory overrides
/// are search inputs and remain in force across document switches and rescans.
pub(crate) enum Presets {
    Discovered(PresetCatalog),
    Explicit(Arc<PresetCatalog>),
}

impl Presets {
    pub(crate) fn catalog(&self) -> &PresetCatalog {
        match self {
            Self::Discovered(catalog) => catalog,
            Self::Explicit(catalog) => catalog,
        }
    }

    fn groove_roots(&self, asset_base: &Path) -> Vec<PathBuf> {
        let mut roots = vec![asset_base.join("presets")];
        for root in self.catalog().roots() {
            if !roots.contains(root) {
                roots.push(root.clone());
            }
        }
        roots
    }
}

/// Resolve the incoming song before committing its graph or changing the
/// active library. The importer and the published editor share this result.
pub(crate) struct ProjectCatalogs {
    base: PathBuf,
    presets: Presets,
    grooves: FilterGrooveCatalog,
    groove_generation: crate::generation::Generation,
}

pub(crate) enum PresetSearch<'a> {
    Directories(&'a [PathBuf]),
    Supplied(&'a Arc<PresetCatalog>),
}

impl PresetSearch<'_> {
    fn instruments(
        self,
        io: &dyn HostIo,
        project: &Path,
        base: &Path,
        config: &UserConfig,
    ) -> Presets {
        match self {
            Self::Supplied(catalog) => Presets::Explicit(Arc::clone(catalog)),
            Self::Directories(extra) => {
                let rooted = rooted_project(base, project);
                Presets::Discovered(io.discover_presets(extra, Some(&rooted), config))
            }
        }
    }

    pub(crate) fn discover_presets(
        self,
        io: &dyn HostIo,
        project: &Path,
        base: &Path,
        config: &UserConfig,
    ) -> Presets {
        self.instruments(io, project, base, config)
    }

    pub(crate) fn discover(
        self,
        io: &dyn HostIo,
        project: &Path,
        base: &Path,
        config: &UserConfig,
        bank_ref: Option<&GrooveBankRef>,
    ) -> ProjectCatalogs {
        let presets = self.instruments(io, project, base, config);
        ProjectCatalogs::from_presets(io, base, presets, bank_ref)
    }
}

// A bare filename lives in the host working directory. Undo may restore
// a different asset base while retaining an authorized Save As destination.
fn rooted_project(base: &Path, project: &Path) -> PathBuf {
    base.join(project.file_name().unwrap_or_default())
}

impl ProjectCatalogs {
    pub(crate) fn from_presets(
        io: &dyn HostIo,
        base: &Path,
        presets: Presets,
        bank_ref: Option<&GrooveBankRef>,
    ) -> Self {
        let grooves = io.load_filter_grooves(bank_ref, base, &presets.groove_roots(base));
        Self {
            base: base.into(),
            presets,
            grooves,
            groove_generation: Default::default(),
        }
    }

    pub(crate) fn base(&self) -> &Path {
        &self.base
    }

    pub(crate) fn presets(&self) -> &PresetCatalog {
        self.presets.catalog()
    }

    pub(crate) fn grooves(&self) -> &[FilterEnvPreset] {
        self.grooves.grooves()
    }

    pub(crate) fn compiled_bank(&self) -> Arc<[CompiledFilterPattern]> {
        self.grooves.compiled_bank()
    }
}

/// A synth can sound without a decoded sample. A sampler-only zone needs
/// at least one decoded source before it can be auditioned.
#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) enum ZoneSamples {
    Optional,
    Ready,
    Missing,
}

/// Discovered sample/preset/groove catalogs, decoded sample bank, asset issues, and background sample loader.
pub struct AssetCatalogs {
    library: SampleLibrary,
    sample_rows: crate::generation::Generation,
    catalogs: ProjectCatalogs,
    extra_presets: Vec<PathBuf>,
    sample_roots: SampleRoots,
    resolved: ResolvedSamples,
    waveforms: Waveforms,
    decoder: decoder::Decoder,
}

/// Decoded buffers and diagnostics for one score. Retaining these shares the
/// sample data without keeping the library or background decoder alive.
#[derive(Clone, Default)]
pub struct ResolvedSamples {
    samples: HashMap<ModuleSampleKey, Arc<SampleData>>,
    issues: Vec<SampleIssue>,
    generation: crate::generation::Generation,
}

impl ResolvedSamples {
    pub(crate) fn generation(&self) -> crate::generation::Generation {
        self.generation.clone()
    }

    pub fn bank(&self) -> SampleBank {
        let mut bank: SampleBank = self
            .samples
            .iter()
            .map(|(&id, s)| (id, Arc::clone(s)))
            .collect();
        cadence_core::runtime::sort_sample_bank(&mut bank);
        bank
    }

    pub fn sample(&self, key: ModuleSampleKey) -> Option<&Arc<SampleData>> {
        self.samples.get(&key)
    }

    pub fn issues(&self) -> &[SampleIssue] {
        &self.issues
    }

    pub(crate) fn required_issues(&self, score: &ScoreWindow) -> Vec<&SampleIssue> {
        self.issues
            .iter()
            .filter(|issue| score.required_rack_ids.contains(&issue.key.rack_id))
            .collect()
    }

    pub(crate) fn ensure_ready(&self, score: &ScoreWindow) -> anyhow::Result<()> {
        let issues: Vec<_> = self.required_issues(score).into_iter().cloned().collect();
        cadence_core::assets::ensure_samples_ready(&issues)
    }
}

impl AssetCatalogs {
    pub(crate) fn sample_rows(&self) -> crate::generation::Generation {
        self.sample_rows.clone()
    }

    pub fn resolved(&self) -> &ResolvedSamples {
        &self.resolved
    }

    pub(super) fn swap_resolved(&mut self, other: &mut ResolvedSamples) {
        std::mem::swap(&mut self.resolved, other);
    }

    pub(crate) fn new(
        library: SampleLibrary,
        catalogs: ProjectCatalogs,
        extra_presets: Vec<PathBuf>,
        sample_roots: SampleRoots,
    ) -> Self {
        Self {
            library,
            sample_rows: Default::default(),
            catalogs,
            extra_presets,
            sample_roots,
            resolved: ResolvedSamples::default(),
            waveforms: Waveforms::default(),
            decoder: Default::default(),
        }
    }

    pub(crate) fn preset_search(&self) -> PresetSearch<'_> {
        match &self.catalogs.presets {
            Presets::Explicit(catalog) => PresetSearch::Supplied(catalog),
            Presets::Discovered(_) => PresetSearch::Directories(&self.extra_presets),
        }
    }

    pub(crate) fn current(&self) -> &ProjectCatalogs {
        &self.catalogs
    }

    pub fn filter_grooves(&self) -> &FilterGrooveCatalog {
        &self.catalogs.grooves
    }

    pub(crate) fn groove_generation(&self) -> crate::generation::Generation {
        self.catalogs.groove_generation.clone()
    }

    pub(in crate::controller::dispatch) fn install_project(
        &mut self,
        io: &dyn HostIo,
        catalogs: ProjectCatalogs,
    ) {
        self.invalidate_samples();
        self.sample_rows.invalidate();
        self.library
            .rebase_with(catalogs.base(), &crate::host_io::SampleFolders(io));
        self.catalogs = catalogs;
    }

    fn resolve_groove_bank_path(&self, io: &dyn HostIo, asset_base: &Path, raw: &Path) -> PathBuf {
        if raw.is_relative() && !io.is_file(raw) {
            let local = asset_base.join(raw);
            if io.is_file(&local) {
                return local;
            }
            for root in self.catalogs.presets.groove_roots(asset_base) {
                let candidate = root.join(raw);
                if io.is_file(&candidate) {
                    return candidate;
                }
            }
        }
        raw.to_path_buf()
    }

    pub(crate) fn waveform(&self, sample: &Arc<SampleData>, frames: Range<usize>) -> Waveform {
        self.waveforms.project(sample, frames)
    }

    fn load_score(&mut self, score: &ScoreWindow, io: &dyn HostIo) -> SampleLoadReport {
        load_project_samples_with(
            score,
            &mut self.library,
            |p| io.is_file(p),
            |p| io.canonicalize(p),
            |p, label| io.load_sample_file(p, label),
        )
    }

    pub(crate) fn sync_score(&mut self, score: &ScoreWindow, io: &dyn HostIo) {
        let report = self.load_score(score, io);
        self.resolved = ResolvedSamples {
            samples: report.bank.into_iter().collect(),
            issues: report.issues,
            generation: Default::default(),
        };
    }

    /// Export may populate the decode cache. It must leave the active score bank intact.
    pub(crate) fn take_samples(
        &mut self,
        scores: &[(u64, ScoreWindow)],
        io: &dyn HostIo,
    ) -> ScheduleSampleLoadReport {
        scores
            .iter()
            .map(|(_, score)| self.load_score(score, io))
            .collect()
    }

    pub(crate) fn zone_samples(&self, rack: u64, zone: &RackZone) -> ZoneSamples {
        let mut samplers = zone
            .modules()
            .iter()
            .filter(|m| matches!(m.kind, ModuleKind::Sampler(_)))
            .peekable();
        if samplers.peek().is_none()
            || zone
                .modules()
                .iter()
                .any(|m| matches!(m.kind, ModuleKind::Vco(_) | ModuleKind::Noise(_)))
        {
            ZoneSamples::Optional
        } else if samplers.any(|m| {
            self.resolved
                .sample(module_sample_key(rack, zone.id(), m.id))
                .is_some()
        }) {
            ZoneSamples::Ready
        } else {
            ZoneSamples::Missing
        }
    }

    pub(crate) fn rack_samples_ready(&self, project: &Project, rack_id: Id) -> Result<()> {
        let Some(rack) = project.rack(rack_id) else {
            return Ok(());
        };
        let Some(voice) = rack.voice_patch() else {
            return Ok(());
        };
        let zone_count = voice.zones().len();
        for (zone_id, zone, mod_id, smp) in voice.sampler_modules() {
            if smp.path.is_none() {
                if zone_count <= 1 {
                    bail!(
                        "Rack '{}' has no sample assigned · choose a WAV in the Sample Browser",
                        rack.name
                    );
                }
                bail!(
                    "Rack '{}' zone '{}' has no sample assigned · choose a WAV in the Sample Browser",
                    rack.name,
                    zone.name()
                );
            }
            let key = module_sample_key(rack_id, zone_id, mod_id);
            ensure!(
                self.resolved().sample(key).is_some(),
                "Rack '{}' zone '{}' sample is unavailable",
                rack.name,
                zone.name()
            );
        }
        Ok(())
    }

    pub(crate) fn missing_in_rack(&self, rack: u64) -> usize {
        self.resolved
            .issues()
            .iter()
            .filter(|issue| issue.key.rack_id == rack)
            .count()
    }
}

impl crate::AssetCatalogs {
    pub fn presets(&self) -> &PresetCatalog {
        self.catalogs.presets()
    }

    pub(crate) fn filter_groove_search_roots(&self) -> Vec<PathBuf> {
        self.catalogs.presets.groove_roots(self.catalogs.base())
    }

    fn scan_presets(&self, io: &dyn HostIo, document: &Document, config: &UserConfig) -> Presets {
        PresetSearch::Directories(&self.extra_presets).instruments(
            io,
            document.save_path(),
            document.asset_base(),
            config,
        )
    }

    pub(super) fn relocate_catalogs(
        &mut self,
        io: &dyn HostIo,
        document: &Document,
        config: &UserConfig,
    ) {
        let next = self.preset_search().discover(
            io,
            document.save_path(),
            document.asset_base(),
            config,
            document.authored_project().groove_bank.as_ref(),
        );
        self.install_project(io, next);
    }

    /// A failed discovery on the same song must preserve the sounding bank.
    pub(in crate::controller::dispatch) fn preset_roots_changed(
        &mut self,
        _: crate::preferences::PresetRootsChanged,
        io: &dyn HostIo,
        document: &Document,
        config: &UserConfig,
    ) {
        if matches!(self.catalogs.presets, Presets::Explicit(_)) {
            return;
        }
        let next = self.preset_search().discover(
            io,
            document.save_path(),
            document.asset_base(),
            config,
            document.authored_project().groove_bank.as_ref(),
        );
        if next.grooves.warnings().is_empty() {
            self.catalogs = next;
        } else {
            self.catalogs.presets = next.presets;
        }
    }

    pub(in crate::controller::dispatch) fn preset_saved(
        &mut self,
        io: &dyn HostIo,
        document: &Document,
        config: &UserConfig,
    ) {
        if matches!(self.catalogs.presets, Presets::Discovered(_)) {
            self.reload_presets(io, document, config);
        }
    }

    pub(in crate::controller::dispatch) fn supply_presets(&mut self, presets: PresetCatalog) {
        self.catalogs.presets = Presets::Explicit(Arc::new(presets));
    }

    pub(in crate::controller::dispatch) fn reload_presets(
        &mut self,
        io: &dyn HostIo,
        document: &Document,
        config: &UserConfig,
    ) {
        self.catalogs.presets = self.scan_presets(io, document, config);
    }

    /// Resolve and validate a candidate while the current audition stays intact.
    pub(in crate::controller::dispatch) fn prepare_grooves(
        &self,
        io: &dyn HostIo,
        path: Option<&Path>,
        project_bank: Option<&GrooveBankRef>,
    ) -> Result<PreparedGrooves> {
        let (catalog, verb) = match path {
            Some(path) => {
                let resolved = self.resolve_groove_bank_path(io, self.catalogs.base(), path);
                (io.load_filter_grooves_file(&resolved)?, "Loaded")
            }
            None => {
                let reloaded = if let Some(reference) = project_bank {
                    let resolved = self.resolve_groove_bank_path(
                        io,
                        self.catalogs.base(),
                        Path::new(&reference.path),
                    );
                    if io.is_file(&resolved) {
                        Some(io.load_filter_grooves_file(&resolved)?)
                    } else {
                        None
                    }
                } else {
                    None
                };
                let catalog = reloaded.unwrap_or_else(|| {
                    io.load_filter_grooves(
                        None,
                        self.catalogs.base(),
                        &self.filter_groove_search_roots(),
                    )
                });
                (catalog, "Reloaded")
            }
        };
        if let Some(error) = catalog.warnings().first() {
            bail!("Filter groove bank unchanged: {error}");
        }
        let count = catalog.len();
        let status = if count == 0 && catalog.source_path().is_none() {
            format!("{verb} Filter Groove Bank (no bank found in preset roots)")
        } else {
            let label = catalog
                .source_path()
                .and_then(Path::file_name)
                .and_then(|name| name.to_str())
                .unwrap_or(cadence_core::filter_patterns::DEFAULT_GROOVE_BANK_FILE);
            format!(
                "{verb} Filter Groove Bank '{label}' ({count} groove{})",
                if count == 1 { "" } else { "s" }
            )
        };
        Ok(PreparedGrooves { catalog, status })
    }
}

pub(in crate::controller::dispatch) struct PreparedGrooves {
    catalog: FilterGrooveCatalog,
    status: String,
}

impl PreparedGrooves {
    pub(super) fn install(self, assets: &mut AssetCatalogs) -> String {
        assets.catalogs.groove_generation.invalidate();
        assets.catalogs.grooves = self.catalog;
        self.status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    use crate::{MemoryHostIo, Project};
    use cadence_core::filter_patterns::FilterEnvPreset;

    #[test]
    fn save_as_history_rebinds_local_grooves_and_preserves_explicit_presets() {
        let io = Arc::new(MemoryHostIo::new("/studio"));
        for (root, slot) in [("a", 1), ("b", 2)] {
            io.insert_filter_grooves_file(
                format!("/studio/{root}/presets/filter_grooves.json"),
                FilterGrooveCatalog::from_grooves(vec![FilterEnvPreset::neutral(slot)]).unwrap(),
            );
        }
        let mut app =
            App::new_with_host_io(Project::empty(), "/studio/a/demo.json".into(), io.clone())
                .unwrap();
        let external = PathBuf::from("/external");
        app.session(crate::SessionOp::SupplyPresets(
            PresetCatalog::from_entries(vec![external.clone()], Vec::new(), Vec::new()),
        ))
        .unwrap();
        app.apply_config(UserConfig::default()).unwrap();

        let check = |app: &App, slot| {
            assert_eq!(
                app.assets().presets().roots(),
                std::slice::from_ref(&external)
            );
            assert!(app.assets().filter_grooves().contains(slot));
            let bank = app.assets().filter_grooves().compiled_bank();
            assert!(Arc::ptr_eq(
                &bank,
                &app.document().compiled().mixer.filter_grooves
            ));
            assert!(Arc::ptr_eq(
                &bank,
                &app.playback().audio_score().mixer.filter_grooves
            ));
        };
        check(&app, 1);
        app.author(crate::ScoreEdit::SetTempo { bpm: 142.0 })
            .unwrap();
        app.session(crate::SessionOp::Save {
            path: "/studio/b/demo.json".into(),
        })
        .unwrap();
        check(&app, 2);
        assert!(
            app.author(crate::HistoryStep::Undo)
                .unwrap()
                .samples_changed
        );
        check(&app, 1);
        assert!(
            app.author(crate::HistoryStep::Redo)
                .unwrap()
                .samples_changed
        );
        check(&app, 2);
        app.session(crate::SessionOp::ReloadPresets).unwrap();
        assert_eq!(
            app.assets().presets().roots(),
            &[PathBuf::from("/studio/b/presets")]
        );
    }
}
