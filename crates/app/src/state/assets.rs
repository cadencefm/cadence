//! Sample banks and their readiness reports are installed together.
use super::SampleWaveformCache;
use crate::{browser, HostIo};
use cadence_core::assets::{
    load_project_samples_with, SampleIssue, SampleLoadReport, ScheduleSampleLoadReport,
};
use cadence_core::filter_patterns::FilterGrooveCatalog;
use cadence_core::presets::PresetCatalog;
use cadence_core::rack::ModuleSampleKey;
use cadence_core::runtime::SampleBank;
use cadence_core::sampler::{SampleData, SampleLibrary};
use cadence_core::score::ScoreWindow;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

/// Discovered sample/preset/groove catalogs, decoded sample bank, asset issues, and background sample loader.
pub struct AssetCatalogs {
    pub library: SampleLibrary,
    pub(crate) presets: PresetCatalog,
    pub(crate) filter_grooves: FilterGrooveCatalog,
    pub(crate) custom_presets: bool,
    samples: HashMap<ModuleSampleKey, Arc<SampleData>>,
    /// Recently displayed sample windows, bounded by the number of possible tiles.
    pub(crate) waveform_windows: RefCell<VecDeque<SampleWaveformCache>>,
    issues: Vec<SampleIssue>,
    pub(crate) browser_loader: Option<browser::BrowserLoader>,
    pub(crate) browser_generation: u64,
}

impl AssetCatalogs {
    pub(crate) fn sample_paths(&self) -> HashMap<ModuleSampleKey, PathBuf> {
        self.samples
            .iter()
            .map(|(&key, sample)| (key, sample.resolved_path.clone()))
            .collect()
    }

    pub(crate) fn new(
        library: SampleLibrary,
        presets: PresetCatalog,
        filter_grooves: FilterGrooveCatalog,
    ) -> Self {
        Self {
            library,
            presets,
            filter_grooves,
            custom_presets: false,
            samples: HashMap::new(),
            waveform_windows: RefCell::default(),
            issues: Vec::new(),
            browser_loader: None,
            browser_generation: 0,
        }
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

    pub(crate) fn samples(&self) -> &HashMap<ModuleSampleKey, Arc<SampleData>> {
        &self.samples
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
