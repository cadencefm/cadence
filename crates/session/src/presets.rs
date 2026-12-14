//! The presets found on disk, and how one is asked for by name.

use cadence_sound::presets::RackPreset;
use cadence_sound::rack::{RackPatch, RackTemplate};
use std::path::{Path, PathBuf};

/// One validated external preset discovered on disk by [`PresetCatalog`].
#[derive(Clone, Debug, PartialEq)]
pub struct PresetEntry {
    pub id: String,
    pub name: String,
    pub category: Option<String>,
    pub path: PathBuf,
    pub patch: RackPatch,
}

fn is_kit_preset(category: Option<&str>, patch: &RackPatch) -> bool {
    category.is_some_and(|c| c.to_ascii_lowercase().contains("kit")) || patch.is_kit()
}

impl PresetEntry {
    /// Materialize this catalog entry as an [`RackPreset`].
    pub fn to_preset(&self) -> RackPreset {
        RackPreset::new(self.name.clone(), self.category.clone(), self.patch.clone())
    }

    /// True when this preset represents a Rack kit (`patch.is_kit()`) or carries a `Kit` category.
    pub fn is_kit(&self) -> bool {
        is_kit_preset(self.category.as_deref(), &self.patch)
    }
}

/// Runtime catalog of external `.json` [`RackPreset`]s scanned from configured `preset_dirs`.
#[derive(Clone, Debug, Default)]
pub struct PresetCatalog {
    roots: Vec<PathBuf>,
    entries: Vec<PresetEntry>,
    warnings: Vec<String>,
}

fn slugify_preset_id(input: &str) -> String {
    let mut slug = String::with_capacity(input.len());
    let mut last_dash = true;
    for ch in input.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if (ch.is_whitespace() || matches!(ch, '-' | '_')) && !last_dash {
            slug.push('-');
            last_dash = true;
        }
    }
    slug.trim_end_matches('-').to_string()
}

/// Pure lookup key normalization (lowercase, spaces/underscores -> hyphen, collapsed).
/// Never hardcodes any patch data; maps only common short aliases onto external preset slugs.
pub fn normalize_preset_key(input: &str) -> String {
    let trimmed = slugify_preset_id(input);
    match trimmed.as_str() {
        "808" | "tr808" => "tr-808".into(),
        "909" | "tr909" => "tr-909".into(),
        "edm" | "edmkit" | "kit" => "edm-kit".into(),
        "303" | "acid" | "tb303" | "tb-303" => "acid-303".into(),
        "lead" => "pulse-lead".into(),
        "pad" => "warm-pad".into(),
        "bass" | "sub" => "sub-bass".into(),
        "hat" => "closed-hat".into(),
        other => other.to_string(),
    }
}

fn compact_alnum(input: &str) -> String {
    input
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

pub fn preset_id_from_path(path: &Path) -> String {
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("preset");
    let stem = file_name
        .strip_suffix(".preset.json")
        .or_else(|| file_name.strip_suffix(".json"))
        .unwrap_or(file_name);
    let clean = slugify_preset_id(stem);
    if clean.is_empty() {
        "preset".into()
    } else {
        clean
    }
}

impl PresetCatalog {
    /// Empty catalog with zero roots, zero entries, and zero errors.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Construct a deterministically sorted catalog from pre-validated entries.
    pub fn from_entries(
        roots: Vec<PathBuf>,
        mut entries: Vec<PresetEntry>,
        warnings: Vec<String>,
    ) -> Self {
        entries.sort_by(|a, b| {
            a.category
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase()
                .cmp(&b.category.as_deref().unwrap_or("").to_ascii_lowercase())
                .then_with(|| {
                    a.name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase())
                })
                .then_with(|| a.id.cmp(&b.id))
        });
        Self {
            roots,
            entries,
            warnings,
        }
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    pub fn entries(&self) -> &[PresetEntry] {
        &self.entries
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// True if `token` names the bare built-in neutral engine default for `template`
    /// (`init`/`default`/`blank`/`synth`, `blank`/`empty`/`sampler`, `kit`, `modular`, etc.).
    pub fn is_bare_default_token(template: RackTemplate, token: &str) -> bool {
        let key = token.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        RackTemplate::parse(&key) == Some(template)
            || matches!(key.as_str(), "blank" | "empty" | "default")
    }

    /// Look up a preset across all categories by slug `id` or display `name`
    /// (case/hyphen/underscore insensitive with standard alias normalization).
    pub fn find(&self, query: &str) -> Option<&PresetEntry> {
        self.find_matching(None, query)
    }

    /// Look up a preset restricted to a single optional category (case-insensitive).
    pub fn find_by_category(&self, category: &str, query: &str) -> Option<&PresetEntry> {
        self.find_matching(Some(category), query)
    }

    fn find_matching(&self, category: Option<&str>, query: &str) -> Option<&PresetEntry> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return None;
        }
        let raw_slug = slugify_preset_id(trimmed);
        let norm = normalize_preset_key(trimmed);
        let compact = compact_alnum(&norm);
        let raw_compact = compact_alnum(trimmed);
        let matches_cat = |e: &&PresetEntry| {
            category.is_none_or(|cat| {
                e.category
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(cat))
            })
        };

        // 1. Exact slugified ID match (takes precedence over short aliases so `bass.json`
        //    and `sub-bass.json` remain independently addressable).
        if let Some(hit) = self
            .entries
            .iter()
            .filter(matches_cat)
            .find(|e| e.id == raw_slug || e.id.eq_ignore_ascii_case(trimmed))
        {
            return Some(hit);
        }
        // 2. Alias-folded ID match (`bass` -> `sub-bass` when no literal `bass.json` exists).
        if let Some(hit) = self
            .entries
            .iter()
            .filter(matches_cat)
            .find(|e| normalize_preset_key(&e.id) == norm)
        {
            return Some(hit);
        }
        // 3. Exact normalized display name match.
        if let Some(hit) = self.entries.iter().filter(matches_cat).find(|e| {
            slugify_preset_id(&e.name) == raw_slug
                || normalize_preset_key(&e.name) == norm
                || e.name.eq_ignore_ascii_case(trimmed)
        }) {
            return Some(hit);
        }
        // 4. Punctuation-stripped match (`pulselead` -> `pulse-lead`, `tr808` -> `tr-808`).
        self.entries.iter().filter(matches_cat).find(|e| {
            let cid = compact_alnum(&e.id);
            let cname = compact_alnum(&e.name);
            cid == compact || cid == raw_compact || cname == compact || cname == raw_compact
        })
    }

    /// Comma-separated preview of available preset IDs for user-facing error hints.
    pub fn names_hint(&self, category: Option<&str>) -> String {
        let ids: Vec<&str> = self
            .entries
            .iter()
            .filter(|e| {
                category.is_none_or(|cat| {
                    e.category
                        .as_deref()
                        .is_some_and(|c| c.eq_ignore_ascii_case(cat))
                })
            })
            .take(12)
            .map(|e| e.id.as_str())
            .collect();
        if ids.is_empty() {
            "none found in preset_dirs (bare defaults remain available)".into()
        } else {
            ids.join(", ")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_catalog_keeps_distinct_slug_ids_while_preserving_alias_lookup() {
        let catalog = PresetCatalog::from_entries(
            Vec::new(),
            vec![
                PresetEntry {
                    id: "bass".into(),
                    name: "Bass".into(),
                    category: Some("Bass".into()),
                    path: PathBuf::from("bass.json"),
                    patch: RackPatch::default_synth(),
                },
                PresetEntry {
                    id: "sub-bass".into(),
                    name: "Sub Bass".into(),
                    category: Some("Bass".into()),
                    path: PathBuf::from("sub-bass.json"),
                    patch: RackPatch::acid_303(),
                },
            ],
            Vec::new(),
        );
        assert_eq!(catalog.entries().len(), 2);
        assert_eq!(catalog.find("bass").unwrap().id, "bass");
        assert_eq!(catalog.find("sub-bass").unwrap().id, "sub-bass");

        let alias_catalog = PresetCatalog::from_entries(
            Vec::new(),
            vec![PresetEntry {
                id: "sub-bass".into(),
                name: "Sub Bass".into(),
                category: Some("Bass".into()),
                path: PathBuf::from("sub-bass.json"),
                patch: RackPatch::acid_303(),
            }],
            Vec::new(),
        );
        assert_eq!(alias_catalog.entries().len(), 1);
        assert_eq!(alias_catalog.find("bass").unwrap().id, "sub-bass");
    }
}
