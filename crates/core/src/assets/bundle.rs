//! A portable project and the exact media files needed to publish it.
use crate::filter_patterns::{
    FilterEnvPreset, FilterGrooveCatalog, GrooveBankRef, DEFAULT_GROOVE_BANK_FILE,
};
use crate::material::Project;
use crate::mixer::LiveFlags;
use crate::rack::{module_sample_key, ModuleSampleKey};
use crate::sampler::MAX_SAMPLE_FILE_BYTES;
use crate::store::BundleReport;
use anyhow::{ensure, Result};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

impl Project {
    /// Traverse assigned sampler locators with their stable rack, zone and module identities.
    fn sample_locators_mut(&mut self) -> impl Iterator<Item = (ModuleSampleKey, &mut String)> {
        self.voice_racks_mut().flat_map(|rack| {
            let id = rack.id;
            rack.voice_patch_mut().into_iter().flat_map(move |patch| {
                patch
                    .sampler_modules_mut()
                    .filter_map(move |(zone, module, sampler)| {
                        Some((module_sample_key(id, zone, module), sampler.path.as_mut()?))
                    })
            })
        })
    }

    /// Rebase the assigned media of an owned project. An unresolved locator
    /// keeps its original text so the user can still identify and repair it.
    #[must_use]
    pub fn remap_sample_locators(
        mut self,
        mut resolve: impl FnMut(ModuleSampleKey, &str) -> Option<String>,
    ) -> Self {
        for (key, locator) in self.sample_locators_mut() {
            if let Some(next) = resolve(key, locator) {
                *locator = next;
            }
        }
        self
    }
}

/// Only the planner can choose output filenames or rewrite the portable graph.
/// Sources come from the same media context as the supplied project.
pub struct PortableBundle {
    project: Project,
    flags: LiveFlags,
    files: Vec<(PathBuf, String)>,
    grooves: Vec<FilterEnvPreset>,
    missing: Vec<String>,
}

impl PortableBundle {
    const SAMPLES: &'static str = "samples";
    const PRESETS: &'static str = "presets";

    pub fn project_path(root: &Path) -> PathBuf {
        root.join("project.json")
    }

    pub fn samples_dir(root: &Path) -> PathBuf {
        root.join(Self::SAMPLES)
    }

    pub fn presets_dir(root: &Path) -> PathBuf {
        root.join(Self::PRESETS)
    }

    pub fn grooves_path(root: &Path) -> PathBuf {
        Self::presets_dir(root).join(DEFAULT_GROOVE_BANK_FILE)
    }

    pub fn prepare(
        project: &Project,
        flags: &LiveFlags,
        grooves_catalog: &FilterGrooveCatalog,
        mut resolve: impl FnMut(ModuleSampleKey, &str) -> Option<PathBuf>,
    ) -> Result<Self> {
        project.validate()?;
        project.validate_flags(flags)?;
        let mut project = project.clone();
        let mut missing = Vec::new();
        let mut names = HashSet::new();
        let mut sources = Vec::new();
        for (key, locator) in project.sample_locators_mut() {
            if let Some(source) = resolve(key, locator) {
                ensure!(
                    source.is_absolute(),
                    "Expected a resolved sample path for {locator}"
                );
                sources.push((locator, source));
            } else {
                // A copied file must never turn an unresolved reference into a different sound.
                if let Some(name) = Path::new(locator).file_name() {
                    names.insert(name.to_string_lossy().to_ascii_lowercase());
                }
                missing.push(locator.clone());
            }
        }

        let mut files = Vec::new();
        let mut assigned = HashMap::new();
        for (locator, source) in sources {
            let relative = assigned.entry(source).or_insert_with_key(|path| {
                let name = unique_name(path, &mut names);
                let relative = format!("./{}/{name}", Self::SAMPLES);
                files.push((path.clone(), name));
                relative
            });
            locator.clone_from(relative);
        }

        let grooves = if !grooves_catalog.is_empty()
            && (project.groove_bank.is_some() || !project.used_filter_groove_slots().is_empty())
        {
            project.groove_bank = Some(GrooveBankRef {
                path: format!("{}/{DEFAULT_GROOVE_BANK_FILE}", Self::PRESETS),
                fingerprint: grooves_catalog.fingerprint(),
            });
            grooves_catalog.grooves().to_vec()
        } else {
            Vec::new()
        };

        project.validate()?;
        Ok(Self {
            project,
            flags: flags.clone(),
            files,
            grooves,
            missing,
        })
    }

    pub fn project(&self) -> &Project {
        &self.project
    }
    pub fn flags(&self) -> &LiveFlags {
        &self.flags
    }
    pub fn grooves(&self) -> &[FilterEnvPreset] {
        &self.grooves
    }
    pub fn missing_samples(&self) -> &[String] {
        &self.missing
    }

    pub fn validate_sample_size(size: u64) -> Result<()> {
        ensure!(
            (1..=MAX_SAMPLE_FILE_BYTES).contains(&size),
            "Invalid sample size ({size} bytes, maximum {MAX_SAMPLE_FILE_BYTES})"
        );
        Ok(())
    }

    /// Each canonical source occurs once. The local name is a single safe component.
    pub fn files(&self) -> impl ExactSizeIterator<Item = (&Path, &str)> {
        self.files
            .iter()
            .map(|(source, name)| (source.as_path(), name.as_str()))
    }

    pub fn report(&self, target: &Path) -> BundleReport {
        BundleReport {
            project_path: Self::project_path(target),
            samples_dir: Self::samples_dir(target),
            samples_copied: self.files.len(),
            missing_samples: self.missing.clone(),
        }
    }
}

fn unique_name(source: &Path, used: &mut HashSet<String>) -> String {
    let raw = source
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("sample");
    let mut clean: String = raw
        .chars()
        .filter_map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '-' | '_' => Some(c),
            c if c.is_whitespace() => Some('_'),
            _ => None,
        })
        .collect();
    if clean.is_empty() || clean.starts_with('.') {
        clean.insert_str(0, "sample_");
    }
    if used.insert(clean.to_ascii_lowercase()) {
        return clean;
    }

    let (stem, ext) = clean
        .rfind('.')
        .map_or((clean.as_str(), ""), |dot| clean.split_at(dot));
    let mut suffix = 2;
    loop {
        let name = format!("{stem}_{suffix}{ext}");
        if used.insert(name.to_ascii_lowercase()) {
            return name;
        }
        suffix += 1;
    }
}
