//! Unified external instrument presets (`RackPreset`) and runtime disk
//! scanner (`PresetCatalog`) for Cadence's unified `RackPatch` instrument model.
//!
//! Zero factory preset patches are compiled into the binary; only the bare
//! neutral engine templates live in code (`RackPatch::from_template`).
//! Missing or empty preset directories degrade gracefully with zero errors.
use crate::config::UserConfig;
use crate::rack::{RackPatch, RackTemplate};
use crate::store;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Maximum external preset JSON file size (512 KiB — safely bounded for 32-zone Racks).
pub const MAX_PRESET_BYTES: u64 = 512 * 1024;

/// Standalone editable instrument preset document for a [`RackPatch`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RackPreset {
    pub version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub patch: RackPatch,
}

/// Current schema version for [`RackPreset`] JSON documents.
pub const RACK_PRESET_VERSION: u32 = 1;

impl RackPreset {
    pub fn new(name: impl Into<String>, category: Option<String>, patch: RackPatch) -> Self {
        Self {
            version: RACK_PRESET_VERSION,
            name: name.into(),
            category,
            patch,
        }
    }

    /// Construct the bare neutral engine default preset for `template` (zero disk I/O).
    pub fn bare_default(template: RackTemplate) -> Self {
        Self::new(
            template.default_preset_name(),
            None,
            RackPatch::from_template(template),
        )
    }

    /// True when this preset represents a Rack kit (`patch.is_kit()`) or carries a `Kit` category.
    pub fn is_kit(&self) -> bool {
        is_kit_preset(self.category.as_deref(), &self.patch)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.version == RACK_PRESET_VERSION,
            "Unsupported instrument preset version {}; expected {RACK_PRESET_VERSION}",
            self.version
        );
        crate::params::validate_entity_name(&self.name, 80, "Preset")?;
        if let Some(cat) = &self.category {
            crate::params::validate_entity_name(cat, 48, "Preset category")?;
        }
        self.patch.validate()
    }
}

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

    /// Resolve local/bundled preset root directories without touching host user config (`$HOME`):
    /// 1. `<project_dir>/presets`
    /// 2. `./presets`
    /// 3. `<CADENCE_WORKSPACE_DIR>/presets` (workspace dev/test root)
    /// 4. `<exe_dir>/presets`
    pub fn bundled_roots(project_path: Option<&Path>) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        let mut push_unique = |candidate: PathBuf| {
            let resolved = candidate.canonicalize().unwrap_or(candidate);
            if resolved.is_dir() && !roots.iter().any(|r| r == &resolved) {
                roots.push(resolved);
            }
        };

        if let Some(proj) = project_path {
            if let Some(parent) = proj.parent().filter(|p| !p.as_os_str().is_empty()) {
                push_unique(parent.join("presets"));
            }
        }
        Self::push_builtin_roots(&mut push_unique);
        roots
    }

    fn push_builtin_roots(push_unique: &mut impl FnMut(PathBuf)) {
        push_unique(PathBuf::from("presets"));
        if let Some(ws) = option_env!("CADENCE_WORKSPACE_DIR").filter(|s| !s.is_empty()) {
            push_unique(Path::new(ws).join("presets"));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                push_unique(dir.join("presets"));
            }
        }
    }

    /// Resolve prioritized existing preset root directories:
    /// 1. `<project_dir>/presets`
    /// 2. Explicit `extra_dirs`
    /// 3. `UserConfig.preset_dirs`
    /// 4. `<user_config_dir>/presets`
    /// 5. `./presets`
    /// 6. `<CADENCE_WORKSPACE_DIR>/presets` (workspace dev/test root)
    /// 7. `<exe_dir>/presets`
    pub fn default_roots(
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        let mut push_unique = |candidate: PathBuf| {
            let resolved = candidate.canonicalize().unwrap_or(candidate);
            if resolved.is_dir() && !roots.iter().any(|r| r == &resolved) {
                roots.push(resolved);
            }
        };

        if let Some(proj) = project_path {
            if let Some(parent) = proj.parent().filter(|p| !p.as_os_str().is_empty()) {
                push_unique(parent.join("presets"));
            }
        }
        for dir in extra_dirs {
            push_unique(dir.clone());
        }
        for dir in &config.preset_dirs {
            if !dir.trim().is_empty() {
                push_unique(store::expand_tilde(dir));
            }
        }
        if let Some(cfg_dir) = UserConfig::default_config_dir() {
            push_unique(cfg_dir.join("presets"));
        }
        Self::push_builtin_roots(&mut push_unique);
        roots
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
    use crate::rack::RackZone;

    #[test]
    fn bare_default_presets_validate_for_every_rack_template() {
        for tmpl in RackTemplate::ALL {
            let preset = RackPreset::bare_default(*tmpl);
            preset.validate().unwrap();
        }
    }

    #[test]
    fn preset_is_kit_composes_rack_is_kit_without_misclassifying_pitched_multisamples() {
        // Pitched multi-zone multisample (zones span key ranges, not single-key pads): NOT a kit.
        let mut multisample = RackPatch::default_sampler();
        let mut low = multisample.zones[0].clone();
        low.id = 1;
        low.name = "Low".into();
        low.low_midi = 24;
        low.high_midi = 59;
        let mut high = multisample.zones[0].clone();
        high.id = 2;
        high.name = "High".into();
        high.low_midi = 60;
        high.high_midi = 96;
        multisample.zones = vec![low, high];
        multisample.kit_name.clear();
        assert!(!multisample.is_kit());

        let ms_preset = RackPreset::new("Grand Piano", Some("Keys".into()), multisample);
        assert!(
            !ms_preset.is_kit(),
            "pitched multi-zone multisample must not be classified as a drum kit"
        );

        // Multi-pad drum kit (single-key pads) without a Kit category: IS a kit via patch.is_kit().
        let mut pad_kit = RackPatch::default_kit();
        pad_kit.kit_name.clear();
        pad_kit.zones = vec![
            RackZone::sample_pad(1, "BD", 36, "factory-samples/tr-808/01-bd.wav"),
            RackZone::sample_pad(2, "SD", 38, "factory-samples/tr-808/02-sd.wav"),
        ];
        assert!(pad_kit.is_kit());
        let pad_preset = RackPreset::new("Custom Pads", None, pad_kit);
        assert!(pad_preset.is_kit());

        // Single-zone kit carrying a kit_name or explicit Kit category: IS a kit.
        let cat_preset = RackPreset::new(
            "One-Pad Kit",
            Some("Drum Kits".into()),
            RackPatch::default_sampler(),
        );
        assert!(cat_preset.is_kit());

        // Single-zone synth without Kit category: NOT a kit.
        let synth_preset = RackPreset::new("Acid 303", Some("Bass".into()), RackPatch::acid_303());
        assert!(!synth_preset.is_kit());
    }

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
