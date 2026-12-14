//! Where a song's groove bank is looked for, and what a groove bank file is called.

use anyhow::Result;
use cadence_model::groove_bank::GrooveBankRef;
use cadence_sound::filter_grooves::GrooveBank;
use std::path::{Path, PathBuf};

pub const DEFAULT_GROOVE_BANK_FILE: &str = "filter_grooves.json";
pub const CUSTOM_GROOVE_BANK_FILE: &str = "custom.grooves.json";

/// Whether a JSON path follows a recognizable Filter Groove Bank naming convention
/// (`filter_grooves.json`, `*.grooves.json`, or `*filter_groove*.json`).
pub fn is_filter_groove_bank_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower == DEFAULT_GROOVE_BANK_FILE
        || lower.ends_with(".grooves.json")
        || (lower.ends_with(".json") && lower.contains("filter_groove"))
}

/// A bank as it was found: the grooves, the file they came from, and what was wrong
/// with the files passed over on the way.
#[derive(Clone, Debug, Default)]
pub struct FoundBank {
    pub bank: GrooveBank,
    pub source: Option<PathBuf>,
    pub warnings: Vec<String>,
}

impl FilterGrooveCatalog {
    /// Search in priority order, keeping errors from earlier roots available
    /// even when a later source can supply a usable bank.
    pub fn discover_with(
        roots: &[PathBuf],
        mut read: impl FnMut(&Path) -> Option<Result<Self>>,
        fallback: impl FnOnce() -> Self,
    ) -> Self {
        let mut warnings = Vec::new();
        for root in roots {
            let candidate = root.join(DEFAULT_GROOVE_BANK_FILE);
            match read(&candidate) {
                Some(Ok(catalog)) => return catalog.with_warnings(warnings),
                Some(Err(error)) => warnings.push(format!("{}: {error:#}", candidate.display())),
                None => {}
            }
        }
        let mut catalog = fallback();
        warnings.append(&mut catalog.warnings);
        catalog.with_warnings(warnings)
    }

    /// Resolve a project's explicit [`GrooveBankRef`] first (verifying its content fingerprint
    /// and surfacing explicit warnings on drift or absence), falling back to root discovery.
    pub fn discover_for_project(
        bank_ref: Option<&GrooveBankRef>,
        asset_base: &Path,
        roots: &[PathBuf],
        mut read: impl FnMut(&Path) -> Option<Result<Self>>,
        fallback: impl FnOnce() -> Self,
    ) -> Self {
        let mut warnings = Vec::new();
        if let Some(reference) = bank_ref {
            let mut candidates = Vec::with_capacity(roots.len() + 1);
            let rel = Path::new(&reference.path);
            candidates.push(asset_base.join(rel));
            for root in roots {
                let candidate = root.join(rel);
                if !candidates.contains(&candidate) {
                    candidates.push(candidate);
                }
            }
            let mut saw_error = false;
            for candidate in &candidates {
                match read(candidate) {
                    Some(Ok(mut catalog)) => {
                        let actual = catalog.fingerprint();
                        if actual != reference.fingerprint {
                            warnings.push(format!(
                                "Project groove bank '{}' changed since save (expected {}, found {})",
                                reference.path, reference.fingerprint, actual
                            ));
                        }
                        warnings.append(&mut catalog.warnings);
                        return catalog.with_warnings(warnings);
                    }
                    Some(Err(error)) => {
                        saw_error = true;
                        warnings.push(format!("{}: {error:#}", candidate.display()));
                    }
                    None => {}
                }
            }
            if !saw_error {
                warnings.push(format!(
                    "Project groove bank '{}' was not found",
                    reference.path
                ));
            }
        }
        let mut catalog = Self::discover_with(roots, read, fallback);
        warnings.append(&mut catalog.warnings);
        catalog.with_warnings(warnings)
    }
}
