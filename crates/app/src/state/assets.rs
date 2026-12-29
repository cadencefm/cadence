//! Catalog discovery, decoded sample readiness and waveform projections.
mod decoder;
mod library;
mod preset;
pub(crate) use preset::PresetNote;
mod waveforms;
pub(crate) use decoder::{SampleIntent, SampleRequest};

use crate::{App, HostIo};
use cadence_core::assets::{
    load_project_samples_with, SampleIssue, SampleLoadReport, ScheduleSampleLoadReport,
};
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::{CompiledFilterPattern, FilterGrooveCatalog};
use cadence_core::midi_map::MidiProfileCatalog;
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

/// An explicit catalog survives settings changes and project switches until
/// the user asks for a full rescan of the configured preset directories.
enum Presets {
    Discovered(PresetCatalog),
    Explicit(PresetCatalog),
}

impl Presets {
    fn discover(io: &dyn HostIo, project: &Path, config: &UserConfig) -> Self {
        Self::Discovered(io.discover_presets(&[], Some(project), config))
    }

    fn catalog(&self) -> &PresetCatalog {
        match self {
            Self::Discovered(catalog) | Self::Explicit(catalog) => catalog,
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

/// A synth can sound without a decoded sample. A sampler-only zone needs
/// at least one decoded source before it can be auditioned.
#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) enum ZoneSamples {
    Optional,
    Ready,
    Missing,
}

pub(crate) enum CatalogRefresh {
    Project,
    Settings,
    Rescan,
    Grooves,
}

/// Discovered sample/preset/groove/controller catalogs, decoded sample bank, asset issues, and background sample loader.
pub struct AssetCatalogs {
    library: SampleLibrary,
    sample_rows: crate::generation::Generation,
    presets: Presets,
    filter_grooves: FilterGrooveCatalog,
    controllers: MidiProfileCatalog,
    samples: HashMap<ModuleSampleKey, Arc<SampleData>>,
    waveforms: Waveforms,
    issues: Vec<SampleIssue>,
    decoder: decoder::Decoder,
    preset: Option<preset::PendingPreset>,
}

impl AssetCatalogs {
    pub(super) fn sample_rows(&self) -> crate::generation::Generation {
        self.sample_rows.clone()
    }

    pub(crate) fn sample_paths(&self) -> HashMap<ModuleSampleKey, PathBuf> {
        self.samples
            .iter()
            .map(|(&key, sample)| (key, sample.resolved_path.clone()))
            .collect()
    }

    pub(crate) fn discover(
        library: SampleLibrary,
        io: &dyn HostIo,
        project: &Path,
        asset_base: &Path,
        config: &UserConfig,
    ) -> Self {
        let presets = Presets::discover(io, project, config);
        let filter_grooves = io.load_filter_grooves(&presets.groove_roots(asset_base));
        Self {
            library,
            sample_rows: Default::default(),
            presets,
            filter_grooves,
            controllers: io.discover_midi_profiles(),
            samples: HashMap::new(),
            waveforms: Waveforms::default(),
            issues: Vec::new(),
            decoder: Default::default(),
            preset: None,
        }
    }

    pub(crate) fn filter_grooves(&self) -> &FilterGrooveCatalog {
        &self.filter_grooves
    }

    pub(crate) fn controllers(&self) -> &MidiProfileCatalog {
        &self.controllers
    }

    pub(crate) fn rescan_controllers(&mut self, io: &dyn HostIo, in_use: Option<&str>) {
        let found = io.discover_midi_profiles();
        self.controllers = found.keeping(&self.controllers, in_use);
    }

    fn install_presets(&mut self, presets: Presets) {
        self.cancel_preset();
        self.presets = presets;
    }

    pub(crate) fn install_grooves(
        &mut self,
        catalog: FilterGrooveCatalog,
    ) -> Arc<[CompiledFilterPattern]> {
        self.filter_grooves = catalog;
        self.filter_grooves.compiled_bank()
    }

    /// Project-local grooves always take priority, even when the instruments
    /// come from an explicit catalog.
    fn refresh(
        &mut self,
        reason: CatalogRefresh,
        io: &dyn HostIo,
        project: &Path,
        asset_base: &Path,
        config: &UserConfig,
    ) -> Option<FilterGrooveCatalog> {
        use CatalogRefresh::{Grooves, Project, Rescan, Settings};
        if matches!(reason, Project) {
            self.cancel_sample_selection();
            self.sample_rows.invalidate();
            self.library
                .rebase_with(asset_base, &crate::host_io::SampleFolders(io));
        }
        match (reason, &self.presets) {
            (Settings, Presets::Explicit(_)) => return None,
            (Project, Presets::Explicit(_)) | (Grooves, _) => {}
            (Project | Settings, Presets::Discovered(_)) | (Rescan, _) => {
                self.install_presets(Presets::discover(io, project, config));
            }
        }
        Some(io.load_filter_grooves(&self.presets.groove_roots(asset_base)))
    }

    pub(crate) fn resolve_groove_bank_path(
        &self,
        io: &dyn HostIo,
        asset_base: &Path,
        raw: &Path,
    ) -> PathBuf {
        if raw.is_relative() && !io.is_file(raw) {
            let local = asset_base.join(raw);
            if io.is_file(&local) {
                return local;
            }
            for root in self.presets.groove_roots(asset_base) {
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
        self.samples = report.bank.into_iter().collect();
        self.issues = report.issues;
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

    pub(crate) fn install_decoded(&mut self, key: ModuleSampleKey, sample: Arc<SampleData>) {
        self.samples.insert(key, sample);
        self.issues.retain(|issue| issue.key != key);
    }

    pub(crate) fn sample(&self, key: ModuleSampleKey) -> Option<&Arc<SampleData>> {
        self.samples.get(&key)
    }

    pub(crate) fn zone_samples(&self, rack: u64, zone: &RackZone) -> ZoneSamples {
        let mut samplers = zone
            .modules
            .iter()
            .filter(|m| matches!(m.kind, ModuleKind::Sampler(_)))
            .peekable();
        if samplers.peek().is_none()
            || zone
                .modules
                .iter()
                .any(|m| matches!(m.kind, ModuleKind::Vco(_) | ModuleKind::Noise(_)))
        {
            ZoneSamples::Optional
        } else if samplers.any(|m| {
            self.samples
                .contains_key(&module_sample_key(rack, zone.id, m.id))
        }) {
            ZoneSamples::Ready
        } else {
            ZoneSamples::Missing
        }
    }

    pub(crate) fn bank(&self) -> SampleBank {
        let mut bank: SampleBank = self
            .samples
            .iter()
            .map(|(&id, s)| (id, Arc::clone(s)))
            .collect();
        cadence_core::runtime::sort_sample_bank(&mut bank);
        bank
    }

    pub(crate) fn issues(&self) -> &[SampleIssue] {
        &self.issues
    }

    pub(crate) fn missing_in_rack(&self, rack: u64) -> usize {
        self.issues
            .iter()
            .filter(|issue| issue.key.rack_id == rack)
            .count()
    }
}

impl App {
    pub fn presets(&self) -> &PresetCatalog {
        self.assets().presets.catalog()
    }

    pub fn filter_grooves(&self) -> &FilterGrooveCatalog {
        self.assets().filter_grooves()
    }

    /// Install the host's explicit instrument preset catalog.
    pub fn set_preset_catalog(&mut self, presets: PresetCatalog) {
        self.assets_mut()
            .install_presets(Presets::Explicit(presets));
    }

    pub(crate) fn filter_groove_search_roots(&self) -> Vec<PathBuf> {
        self.assets().presets.groove_roots(self.doc().asset_base())
    }

    pub(crate) fn refresh_catalogs(&mut self, reason: CatalogRefresh) {
        let owners = self.owners();
        if let Some(catalog) = owners.assets.refresh(
            reason,
            owners.io,
            owners.doc.save_path(),
            owners.doc.asset_base(),
            owners.preferences.get(),
        ) {
            self.set_filter_grooves(catalog);
        }
    }

    /// Rescan instrument presets and filter grooves from configured directories.
    pub fn reload_presets(&mut self) {
        self.refresh_catalogs(CatalogRefresh::Rescan);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, MemoryHostIo, Project};
    use cadence_core::filter_patterns::FilterEnvPreset;
    use cadence_core::store::Destination;

    #[test]
    fn undo_keeps_the_saved_directory_grooves_and_explicit_presets() {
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
        // The other song's folder is among the chosen ones, below this song's.
        let chosen = ["/external", "/studio/a/presets", "/studio/b/presets"].map(PathBuf::from);
        app.set_preset_catalog(PresetCatalog::from_entries(
            chosen.to_vec(),
            Vec::new(),
            Vec::new(),
        ));
        app.apply_config(UserConfig::default()).unwrap();

        let check = |app: &App, slot| {
            assert_eq!(app.presets().roots(), chosen);
            assert!(app.filter_grooves().contains(slot));
            let bank = app.filter_grooves().compiled_bank();
            assert!(Arc::ptr_eq(
                &bank,
                &app.compiled_project().mixer.filter_grooves
            ));
            assert!(Arc::ptr_eq(
                &bank,
                &app.audio_project().mixer.filter_grooves
            ));
        };
        check(&app, 1);
        app.apply(Action::SetTempo { bpm: 142.0 }).unwrap();
        app.apply(Action::Save {
            to: Destination::unused("/studio/b/demo.json"),
        })
        .unwrap();
        check(&app, 2);
        assert!(!app.apply(Action::Undo).unwrap().samples_changed);
        assert!(app.dirty());
        check(&app, 2);
        assert!(!app.apply(Action::Redo).unwrap().samples_changed);
        assert!(!app.dirty());
        check(&app, 2);
        app.apply(Action::ReloadPresets).unwrap();
        assert!(app.presets().roots().is_empty());
    }
}
