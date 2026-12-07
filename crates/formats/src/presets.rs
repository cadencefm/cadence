//! Bounded [`SubgraphPreset`] discovery and lookup catalog for format importers.

use anyhow::Result;
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::is_filter_groove_bank_path;
use cadence_core::graph::{load_preset, GroupKind, NodeBody, SubgraphPreset};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_PRESET_FILES: usize = 2_048;
const MAX_PRESET_SCAN_ITEMS: usize = 16_384;

/// One validated [`SubgraphPreset`] entry indexed inside [`SubgraphPresetCatalog`].
#[derive(Clone, Debug, PartialEq)]
pub struct SubgraphPresetEntry {
    pub id: String,
    pub path: Option<PathBuf>,
    pub preset: SubgraphPreset,
}

impl SubgraphPresetEntry {
    /// True when this preset carries a `Kit` category, contains a [`NodeBody::Split`] router,
    /// or defines a [`GroupKind::Kit`] group.
    pub fn is_kit(&self) -> bool {
        self.preset
            .category
            .as_deref()
            .is_some_and(|c| c.to_ascii_lowercase().contains("kit"))
            || self
                .preset
                .graph
                .nodes()
                .values()
                .any(|n| matches!(n.body, NodeBody::Split(_)))
            || self
                .preset
                .graph
                .groups()
                .values()
                .any(|g| g.kind == GroupKind::Kit)
    }
}

/// Normalize a preset identifier or display name into a canonical lookup key.
pub fn normalize_preset_key(raw: &str) -> String {
    let key: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let collapsed = key
        .split('-')
        .filter(|seg| !seg.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    match collapsed.as_str() {
        "303" | "tb-303" | "tb303" | "acid303" => "acid-303".into(),
        "808" | "tr808" => "tr-808".into(),
        "909" | "tr909" => "tr-909".into(),
        _ => collapsed,
    }
}

fn preset_id_from_path(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("preset");
    stem.strip_suffix(".cadpreset")
        .or_else(|| stem.strip_suffix(".CADPRESET"))
        .unwrap_or(stem)
        .to_string()
}

/// Runtime catalog of external [`SubgraphPreset`] JSON files for song format importers.
///
/// Missing directories or non-subgraph JSON files never fail discovery; callers receive
/// clean fallback synthesis sub-graphs and non-fatal notices when external presets are absent.
#[derive(Clone, Debug, Default)]
pub struct SubgraphPresetCatalog {
    roots: Vec<PathBuf>,
    entries: Vec<SubgraphPresetEntry>,
    warnings: Vec<String>,
}

impl SubgraphPresetCatalog {
    pub fn empty() -> Self {
        Self::default()
    }

    /// Construct an in-memory catalog from `(id, preset)` pairs, validating every preset.
    pub fn from_presets<I, S>(presets: I) -> Result<Self>
    where
        I: IntoIterator<Item = (S, SubgraphPreset)>,
        S: Into<String>,
    {
        let mut entries = Vec::new();
        let mut seen = HashSet::new();
        for (id, preset) in presets {
            preset.validate()?;
            let id_str = id.into();
            let key = normalize_preset_key(&id_str);
            if seen.insert(key) {
                entries.push(SubgraphPresetEntry {
                    id: id_str,
                    path: None,
                    preset,
                });
            }
        }
        Ok(Self {
            roots: Vec::new(),
            entries,
            warnings: Vec::new(),
        })
    }

    /// Standard search root order (highest priority first):
    /// `extra_dirs` -> project-adjacent `presets/` -> `config.preset_dirs` -> user config `presets/` -> `./presets/`.
    pub fn default_roots(
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> Vec<PathBuf> {
        config.default_preset_roots(extra_dirs, project_path)
    }

    /// Discover and scan all default preset roots cleanly without failing on missing paths.
    pub fn discover_default(
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
        config: &UserConfig,
    ) -> Self {
        let roots = Self::default_roots(extra_dirs, project_path, config);
        Self::discover(&roots)
    }

    /// Scan ONLY the explicitly supplied root directories using bounded reads.
    pub fn discover(roots: &[PathBuf]) -> Self {
        let mut unique_roots = Vec::new();
        for root in roots {
            let resolved = root.canonicalize().unwrap_or_else(|_| root.clone());
            if resolved.is_dir() && !unique_roots.iter().any(|r| r == &resolved) {
                unique_roots.push(resolved);
            }
        }
        let mut catalog = Self {
            roots: unique_roots,
            entries: Vec::new(),
            warnings: Vec::new(),
        };
        catalog.rescan();
        catalog
    }

    pub fn rescan(&mut self) {
        self.entries.clear();
        self.warnings.clear();
        let mut visited_dirs: HashSet<PathBuf> = HashSet::new();
        let mut seen_ids: HashSet<String> = HashSet::new();
        let mut scanned_items = 0usize;

        'roots: for root in &self.roots {
            let mut stack = vec![root.clone()];
            while let Some(dir) = stack.pop() {
                let Ok(real_dir) = dir.canonicalize() else {
                    continue;
                };
                if !visited_dirs.insert(real_dir) {
                    continue;
                }
                let Ok(read_dir) = fs::read_dir(&dir) else {
                    continue;
                };
                let remaining = MAX_PRESET_SCAN_ITEMS.saturating_sub(scanned_items);
                let mut children: Vec<PathBuf> = read_dir
                    .flatten()
                    .take(remaining.saturating_add(1))
                    .map(|e| e.path())
                    .collect();
                let hit_item_limit = children.len() > remaining;
                if hit_item_limit {
                    children.truncate(remaining);
                }
                scanned_items = scanned_items.saturating_add(children.len());
                children.sort();

                let mut subdirs = Vec::new();
                for child in children {
                    let Ok(meta) = fs::symlink_metadata(&child) else {
                        continue;
                    };
                    if meta.file_type().is_dir() {
                        subdirs.push(child);
                        continue;
                    }
                    if !child.is_file() {
                        continue;
                    }
                    let is_json = child
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
                    if !is_json || is_filter_groove_bank_path(&child) {
                        continue;
                    }
                    if self.entries.len() >= MAX_PRESET_FILES {
                        self.warnings.push(format!(
                            "Preset catalog reached limit ({MAX_PRESET_FILES} presets)"
                        ));
                        break 'roots;
                    }
                    match load_preset(&child) {
                        Ok(preset) => {
                            let id = preset_id_from_path(&child);
                            let key = normalize_preset_key(&id);
                            if seen_ids.insert(key) {
                                self.entries.push(SubgraphPresetEntry {
                                    id,
                                    path: Some(child),
                                    preset,
                                });
                            }
                        }
                        Err(err) => {
                            self.warnings.push(format!(
                                "Skipped non-subgraph or invalid preset {}: {err:#}",
                                child.display()
                            ));
                        }
                    }
                }
                for subdir in subdirs.into_iter().rev() {
                    stack.push(subdir);
                }
                if hit_item_limit {
                    self.warnings.push(format!(
                        "Preset scan reached item limit ({MAX_PRESET_SCAN_ITEMS})"
                    ));
                    break 'roots;
                }
            }
        }
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    pub fn entries(&self) -> &[SubgraphPresetEntry] {
        &self.entries
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Look up a preset by ID or display name (case/separator-insensitive).
    pub fn find(&self, query: &str) -> Option<&SubgraphPresetEntry> {
        let needle = normalize_preset_key(query);
        if needle.is_empty() {
            return None;
        }
        self.entries.iter().find(|entry| {
            normalize_preset_key(&entry.id) == needle
                || normalize_preset_key(&entry.preset.name) == needle
        })
    }

    /// Look up a preset matching both `category` (substring, case-insensitive) and `query`.
    pub fn find_by_category(&self, category: &str, query: &str) -> Option<&SubgraphPresetEntry> {
        let cat_lower = category.trim().to_ascii_lowercase();
        let needle = normalize_preset_key(query);
        if needle.is_empty() {
            return None;
        }
        self.entries.iter().find(|entry| {
            let cat_ok = if cat_lower == "kit" {
                entry.is_kit()
            } else {
                entry
                    .preset
                    .category
                    .as_deref()
                    .is_some_and(|c| c.to_ascii_lowercase().contains(&cat_lower))
            };
            cat_ok
                && (normalize_preset_key(&entry.id) == needle
                    || normalize_preset_key(&entry.preset.name) == needle)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::graph::{
        save_preset, BusSpec, EventRoute, GroupKind, GroupScope, InPort, NodeBody, OutPort,
        ProjectGraph, SplitSpec, WirePayload,
    };
    use cadence_core::rack::{VcaModule, VcoModule};
    use std::collections::BTreeSet;

    fn make_kit_preset(name: &str) -> SubgraphPreset {
        let mut g = ProjectGraph::new();
        let split = g
            .insert_node(
                format!("{name} Split"),
                NodeBody::Split(SplitSpec::default()),
            )
            .unwrap();
        let vco = g
            .insert_node("BD Osc", NodeBody::Vco(VcoModule::default()))
            .unwrap();
        let vca = g
            .insert_node("BD VCA", NodeBody::Vca(VcaModule::default()))
            .unwrap();
        let bus = g
            .insert_node(format!("{name} Bus"), NodeBody::Bus(BusSpec::group()))
            .unwrap();
        g.connect_wire(
            (split, OutPort::Out),
            (vco, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(36)),
        )
        .unwrap();
        g.connect_wire(
            (vco, OutPort::Out),
            (vca, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
        g.connect_wire(
            (vca, OutPort::Out),
            (bus, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
        let members = BTreeSet::from([split, vco, vca, bus]);
        let gid = g
            .create_group(name, GroupScope::Visual, members.clone())
            .unwrap();
        g.group_mut(gid).unwrap().kind = GroupKind::Kit;
        let mut preset = SubgraphPreset::extract(&g, name, Some("kit".into()), &members).unwrap();
        preset.entry_port = Some((split, InPort::Events));
        preset.exit_port = Some((bus, OutPort::Out));
        preset
    }

    fn make_synth_preset(name: &str) -> SubgraphPreset {
        let mut g = ProjectGraph::new();
        let vco = g
            .insert_node(name, NodeBody::Vco(VcoModule::default()))
            .unwrap();
        let members = BTreeSet::from([vco]);
        g.create_group(name, GroupScope::poly_default(), members.clone())
            .unwrap();
        SubgraphPreset::extract(&g, name, Some("synth".into()), &members).unwrap()
    }

    #[test]
    fn catalog_scans_cadpreset_stems_respects_root_priority_and_skips_invalid_or_groove_files() {
        let hi_dir = tempfile::tempdir().unwrap();
        let lo_dir = tempfile::tempdir().unwrap();
        let sub_a = lo_dir.path().join("a_sub");
        let sub_b = lo_dir.path().join("b_sub");
        fs::create_dir_all(&sub_a).unwrap();
        fs::create_dir_all(&sub_b).unwrap();

        save_preset(
            &hi_dir.path().join("tr-808.cadpreset.json"),
            &make_kit_preset("Custom 808"),
        )
        .unwrap();
        save_preset(
            &lo_dir.path().join("TR_808.json"),
            &make_kit_preset("Fallback 808"),
        )
        .unwrap();
        save_preset(
            &sub_a.join("tr-909.cadpreset.json"),
            &make_kit_preset("Studio 909"),
        )
        .unwrap();
        save_preset(
            &sub_b.join("acid-303.json"),
            &make_synth_preset("TB-303 Lead"),
        )
        .unwrap();
        fs::write(lo_dir.path().join("pcf.grooves.json"), b"[]").unwrap();
        fs::write(lo_dir.path().join("broken.json"), b"{not valid").unwrap();

        let cat = SubgraphPresetCatalog::discover(&[
            hi_dir.path().to_path_buf(),
            lo_dir.path().to_path_buf(),
        ]);
        assert_eq!(cat.entries().len(), 3);
        assert_eq!(cat.warnings().len(), 1);
        assert_eq!(cat.find("808").unwrap().preset.name, "Custom 808");
        assert!(cat.find("808").unwrap().is_kit());
        assert_eq!(
            cat.find_by_category("kit", "tr909").unwrap().preset.name,
            "Studio 909"
        );
        assert_eq!(
            cat.find_by_category("synth", "tb303").unwrap().preset.name,
            "TB-303 Lead"
        );
        assert!(!cat.find("tb303").unwrap().is_kit());
        // Deterministic lexicographical subdirectory order (`a_sub` before `b_sub`).
        assert_eq!(cat.entries()[1].id, "tr-909");
        assert_eq!(cat.entries()[2].id, "acid-303");
    }
}
