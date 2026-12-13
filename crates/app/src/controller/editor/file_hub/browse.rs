//! File Hub directory listing, bounded header peek/preview, row builders, and Quick/Browse/Import navigation.
use super::{FileEntryKind, FileHubEntry, FileHubState, FileHubTab};
use crate::*;
use cadence_core::assets::PortableBundle;
use std::collections::{HashMap, HashSet};

/// Maximum recent projects listed on the unfiltered Quick Open tab so Bundled Examples and
/// Live Takes stay immediately visible without scrolling; `/` search matches the full list.
const MAX_QUICK_RECENT: usize = 8;

const SECTION_FILES: &str = "FILES";
const SECTION_IMPORT_FILES: &str = "IMPORTABLE (SONGS / PRESETS / GROOVES / MIDI / TAKES)";

/// Cursor position for landing cleanly inside a directory browser: selects the first actual
/// child entry (bundle, folder, or file) rather than `..`, falling back to `..` if the folder
/// is empty or `0` if no directory section is present.
pub(super) fn first_dir_entry_cursor(entries: &[FileHubEntry]) -> usize {
    let is_dir_section = |sec: &str| sec == SECTION_FILES || sec == SECTION_IMPORT_FILES;
    entries
        .iter()
        .position(|e| is_dir_section(e.section) && e.kind != FileEntryKind::ParentDir)
        .or_else(|| {
            entries
                .iter()
                .position(|e| is_dir_section(e.section) && e.kind == FileEntryKind::ParentDir)
        })
        .unwrap_or(0)
}

struct ScannedDir {
    bundles: Vec<(String, PathBuf)>,
    dirs: Vec<(String, PathBuf)>,
    files: Vec<(String, FileEntryKind, PathBuf)>,
}

/// Filter keystrokes share a bounded set of metadata reads for the current
/// listing. Large directories still offer every row for explicit inspection.
#[derive(Debug, Default)]
pub(super) struct JsonIndex {
    summaries: HashMap<PathBuf, Option<FileMetadataSummary>>,
    bytes: u64,
}

impl JsonIndex {
    /// Bound seeks for small files independently of the total byte budget.
    const MAX_PROBES: usize = 128;

    fn entry_kind(&mut self, io: &dyn HostIo, path: &Path) -> FileEntryKind {
        if let Some(summary) = self.summaries.get(path) {
            return classify_json(path, summary.as_ref());
        }
        // Across all roots, budget at most one project-sized metadata scan.
        let remaining = cadence_core::store::MAX_PROJECT_BYTES - self.bytes;
        if self.summaries.len() < Self::MAX_PROBES && remaining > 0 {
            if let Some(size) = io.file_len(path).ok().filter(|&size| size <= remaining) {
                self.bytes += size;
                let summary = io.peek_file_summary(path);
                let kind = classify_json(path, summary.as_ref());
                self.summaries.insert(path.to_owned(), summary);
                return kind;
            }
        }
        // Keep conventionally named banks discoverable even in a large library.
        classify_json(path, None)
    }
}

impl FileHubState {
    pub(super) fn invalidate_listing(&mut self) {
        self.json_index = JsonIndex::default();
        self.preview_cache.clear();
    }
}

fn scan_dir_entries(
    io: &dyn HostIo,
    dir: &Path,
    json: &mut JsonIndex,
    detect_bundles: bool,
    matches: &impl Fn(&str, &str) -> bool,
) -> ScannedDir {
    let mut bundles = Vec::new();
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    if let Ok(mut read) = io.read_dir(dir) {
        // Keep the probe order stable when the filesystem order changes.
        read.sort_by_cached_key(|entry| entry.file_name.to_ascii_lowercase());
        for entry in read {
            let name = entry.file_name;
            let path = entry.path;
            if name.starts_with('.') {
                continue;
            }
            if entry.is_dir {
                if detect_bundles && is_portable_bundle_dir(io, &path) {
                    if matches(&name, "bundle") {
                        bundles.push((name, path));
                    }
                } else if matches(&name, "") {
                    dirs.push((name, path));
                }
            } else if entry.is_file {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let kind = if is_take_jsonl_path(&path) {
                    Some(FileEntryKind::Take)
                } else if let Some(spec) = crate::find_import_format_by_ext(io, &ext) {
                    Some(FileEntryKind::ExternalImport(spec.badge))
                } else if ext == "json" {
                    Some(json.entry_kind(io, &path))
                } else {
                    None
                };
                if let Some(kind) = kind {
                    if matches(&name, kind.badge()) {
                        files.push((name, kind, path));
                    }
                }
            }
        }
    }
    ScannedDir {
        bundles,
        dirs,
        files,
    }
}

fn push_scanned_entries(
    entries: &mut Vec<FileHubEntry>,
    section: &'static str,
    scanned: ScannedDir,
    io: &dyn HostIo,
    skip_seen: Option<&mut HashSet<PathBuf>>,
) {
    let mut skip_seen = skip_seen;
    let mut allow = |path: &Path| {
        if let Some(seen) = skip_seen.as_deref_mut() {
            let canon = io.canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            seen.insert(canon)
        } else {
            true
        }
    };
    for (name, path) in scanned.bundles {
        if allow(&path) {
            entries.push(FileHubEntry {
                section,
                kind: FileEntryKind::Bundle,
                label: name,
                detail: "portable bundle · project.json + samples/".into(),
                path,
                preset_id: None,
            });
        }
    }
    for (name, path) in scanned.dirs {
        if allow(&path) {
            entries.push(FileHubEntry {
                section,
                kind: FileEntryKind::Dir,
                label: format!("{name}/"),
                detail: "folder".into(),
                path,
                preset_id: None,
            });
        }
    }
    for (name, kind, path) in scanned.files {
        if allow(&path) {
            entries.push(FileHubEntry {
                section,
                kind,
                label: name,
                detail: kind.badge().into(),
                path,
                preset_id: None,
            });
        }
    }
}

pub(super) fn is_take_jsonl_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with(".take.jsonl"))
}

fn is_portable_bundle_dir(io: &dyn HostIo, dir: &Path) -> bool {
    io.is_file(&PortableBundle::project_path(dir)) && io.is_dir(&PortableBundle::samples_dir(dir))
}

/// A recognized summary takes precedence over the filename and directory.
/// Naming hints cover deferred rows and identify the decoder for malformed files.
pub(super) fn classify_json(path: &Path, summary: Option<&FileMetadataSummary>) -> FileEntryKind {
    use FileMetadataSummary::*;
    match summary {
        Some(Project { .. } | UnsupportedProject { .. }) => return FileEntryKind::Project,
        Some(MidiProfile { .. }) => return FileEntryKind::MidiProfile,
        Some(FilterGrooveBank { .. }) => return FileEntryKind::FilterGrooveBank,
        Some(RackPreset { .. }) => return FileEntryKind::RackPreset,
        Some(TooLarge { .. }) => return FileEntryKind::Json,
        Some(Unparseable | Unknown) | None => {}
    }
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if name.ends_with(".midi.json") || name.contains("midi_profile") {
        return FileEntryKind::MidiProfile;
    }
    if cadence_core::filter_patterns::is_filter_groove_bank_path(path) {
        return FileEntryKind::FilterGrooveBank;
    }
    if name.ends_with(".preset.json") {
        return FileEntryKind::RackPreset;
    }
    FileEntryKind::Json
}

pub(super) fn peek_file_preview(io: &dyn HostIo, path: &Path, kind: FileEntryKind) -> String {
    match kind {
        FileEntryKind::NewProject => {
            "Start a blank Cadence project using your Settings defaults (prompts if unsaved)".into()
        }
        FileEntryKind::ParentDir => "Go to parent directory".into(),
        FileEntryKind::Dir => format!("Folder · {}", path.display()),
        FileEntryKind::Bundle => {
            let proj_preview = peek_file_preview(
                io,
                &PortableBundle::project_path(path),
                FileEntryKind::Project,
            );
            let sample_count = io
                .read_dir(&PortableBundle::samples_dir(path))
                .map(|entries| entries.into_iter().filter(|e| e.is_file).count())
                .unwrap_or(0);
            format!(
                "Portable Bundle ({sample_count} sample{}) · {proj_preview}",
                if sample_count == 1 { "" } else { "s" }
            )
        }
        FileEntryKind::Take => io
            .load_take(path, true)
            .and_then(|take| {
                let bars = take.review()?.bars().len();
                Ok(format!(
                    "Live Take · \"{}\" · {}",
                    take.header.project.title,
                    crate::view::take_description(bars, take.events.len())
                ))
            })
            .unwrap_or_else(|err| format!("Live Take ({err:#})")),
        FileEntryKind::ExternalImport(_) => {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            let Some(spec) = crate::find_import_format_for_path(io, path) else {
                return match io.peek_import_header_bytes(ext, &[], "External Song") {
                    Ok(line) => line,
                    Err(err) => format!("{err}"),
                };
            };
            let fallback = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(spec.label);
            let parsed = io
                .read_bounded(path, spec.max_bytes)
                .and_then(|bytes| io.peek_import_header_bytes(ext, &bytes, fallback));
            match parsed {
                Ok(line) => line,
                Err(err) => format!("{} ({err})", spec.label),
            }
        }
        FileEntryKind::Project
        | FileEntryKind::Example
        | FileEntryKind::RackPreset
        | FileEntryKind::FilterGrooveBank
        | FileEntryKind::Json
        | FileEntryKind::MidiProfile => json_preview(path, io.peek_file_summary(path).as_ref()),
    }
}

fn json_preview(path: &Path, summary: Option<&FileMetadataSummary>) -> String {
    match summary {
        Some(FileMetadataSummary::TooLarge { bytes }) => {
            format!("Large JSON file ({:.1} MB)", *bytes as f64 / 1_048_576.0)
        }
        Some(FileMetadataSummary::UnsupportedProject { reason }) => reason.clone(),
        Some(FileMetadataSummary::Unparseable) => "Unparseable JSON file".into(),
        Some(FileMetadataSummary::Project {
            title,
            bars,
            bpm,
            racks,
            nodes,
        }) => format!(
            "Cadence Project · \"{title}\" · {bars} bars @ {bpm:.1} BPM · {racks} rack{} · {nodes} node{}",
            if *racks == 1 { "" } else { "s" },
            if *nodes == 1 { "" } else { "s" }
        ),
        Some(FileMetadataSummary::MidiProfile { name, mappings }) => {
            format!("MIDI Profile · \"{name}\" · {mappings} mappings")
        }
        Some(FileMetadataSummary::FilterGrooveBank { grooves }) => format!(
            "Filter Groove Bank · {grooves} groove{}",
            if *grooves == 1 { "" } else { "s" }
        ),
        Some(FileMetadataSummary::RackPreset {
            name,
            category,
            zones,
        }) => {
            let cat = category.as_deref().unwrap_or("Rack");
            if *zones > 0 {
                format!("{cat} Preset · \"{name}\" · {zones}z")
            } else {
                format!("{cat} Preset · \"{name}\"")
            }
        }
        Some(FileMetadataSummary::Unknown) => format!("JSON file · {}", path.display()),
        None => format!("{}", path.display()),
    }
}

fn discover_bundled_examples(io: &dyn HostIo, project_dir: &Path) -> Vec<FileHubEntry> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut roots = Vec::new();
    if let Some(installed) = io.bundled_examples_dir() {
        roots.push(installed);
    } else {
        for base in [Some(project_dir), io.current_dir().ok().as_deref()]
            .into_iter()
            .flatten()
        {
            for ancestor in base.ancestors().take(4) {
                let path = ancestor.join("examples");
                if !roots.contains(&path) {
                    roots.push(path);
                }
            }
        }
    }
    for ex_dir in roots {
        let Ok(mut entries) = io.read_dir(&ex_dir) else {
            continue;
        };
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        for entry in entries {
            let candidate = if entry.is_dir {
                PortableBundle::project_path(&entry.path)
            } else if entry
                .path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            {
                entry.path.clone()
            } else {
                continue;
            };
            if !io.is_file(&candidate) {
                continue;
            }
            let canon = io
                .canonicalize(&candidate)
                .unwrap_or_else(|_| candidate.clone());
            if !seen.insert(canon) {
                continue;
            }
            let folder_name = candidate
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("example");
            let label = match folder_name {
                "demo" => "Afterglow (Flagship EDM Demo)".into(),
                "meridian" => "Meridian (Arrangement Space)".into(),
                "glass-cathedral" => "Glass Cathedral (Ambient Poly)".into(),
                other => other.replace('-', " "),
            };
            found.push(FileHubEntry {
                section: "BUNDLED EXAMPLES",
                kind: FileEntryKind::Example,
                label,
                detail: candidate
                    .strip_prefix(ex_dir.parent().unwrap_or(&ex_dir))
                    .unwrap_or(&candidate)
                    .display()
                    .to_string(),
                path: candidate,
                preset_id: None,
            });
        }
    }
    found
}

fn recent_project_label(path: &Path) -> String {
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("project");
    if file_name.eq_ignore_ascii_case("project.json") {
        if let Some(parent_name) = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
        {
            return format!("{parent_name}/{file_name}");
        }
    }
    file_name.to_string()
}

impl App {
    pub(super) fn refresh_file_hub_entries(&self, hub: &mut FileHubState) {
        let io = self.io.as_ref();
        let mut entries = Vec::new();
        let query = hub.query.trim().to_ascii_lowercase();
        let matches = |label: &str, detail: &str| {
            query.is_empty()
                || label.to_ascii_lowercase().contains(&query)
                || detail.to_ascii_lowercase().contains(&query)
        };

        if hub.tab == FileHubTab::Quick {
            let mut seen_quick = HashSet::new();
            if matches(
                "New Blank Project",
                "Start a blank project with Settings defaults",
            ) {
                entries.push(FileHubEntry {
                    section: "PROJECT",
                    kind: FileEntryKind::NewProject,
                    label: "New Blank Project".into(),
                    detail: "Start a blank project with Settings defaults".into(),
                    path: PathBuf::from("<new-blank-project>"),
                    preset_id: None,
                });
            }

            let mut recent_added = 0usize;
            for recent in &self.config().recent_projects {
                if query.is_empty() && recent_added >= MAX_QUICK_RECENT {
                    break;
                }
                if !io.exists(recent) {
                    continue;
                }
                let kind = if let Some(spec) = crate::find_import_format_for_path(io, recent) {
                    FileEntryKind::ExternalImport(spec.badge)
                } else {
                    hub.json_index.entry_kind(io, recent)
                };
                let label = recent_project_label(recent);
                let detail = recent
                    .parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                if matches(&label, &detail) {
                    let canon = io.canonicalize(recent).unwrap_or_else(|_| recent.clone());
                    seen_quick.insert(canon);
                    entries.push(FileHubEntry {
                        section: "RECENT",
                        kind,
                        label,
                        detail,
                        path: recent.clone(),
                        preset_id: None,
                    });
                    recent_added += 1;
                }
            }

            for ex in discover_bundled_examples(io, self.document().asset_base()) {
                if matches(&ex.label, &ex.detail) {
                    let canon = io
                        .canonicalize(&ex.path)
                        .unwrap_or_else(|_| ex.path.clone());
                    seen_quick.insert(canon);
                    entries.push(ex);
                }
            }

            // Named performances take priority over automatic journals in a shared session.
            let project_dir = self.document().asset_base();
            let take_dirs = [
                (project_dir.join("takes"), "takes/ · .take.jsonl"),
                (project_dir.clone(), ".take.jsonl"),
                (
                    cadence_core::store::journal_directory(&project_dir.join("takes")),
                    "Session journal · .take.jsonl",
                ),
            ];
            for (dir_path, detail_label) in take_dirs {
                if let Ok(mut take_entries) = io.read_dir(&dir_path) {
                    take_entries.sort_by(|a, b| a.file_name.cmp(&b.file_name));
                    for entry in take_entries {
                        if entry.is_file && is_take_jsonl_path(&entry.path) {
                            let canon = io
                                .canonicalize(&entry.path)
                                .unwrap_or_else(|_| entry.path.clone());
                            if !seen_quick.contains(&canon)
                                && matches(&entry.file_name, detail_label)
                            {
                                seen_quick.insert(canon);
                                entries.push(FileHubEntry {
                                    section: "LIVE TAKES",
                                    kind: FileEntryKind::Take,
                                    label: entry.file_name,
                                    detail: detail_label.into(),
                                    path: entry.path,
                                    preset_id: None,
                                });
                            }
                        }
                    }
                }
            }

            // When actively filtering on Quick Open (`/`), also match items in the current folder
            // so `gf /foo <Enter>` finds local projects, bundles, presets, or folders immediately
            // without cluttering the default unfiltered Quick view.
            if !query.is_empty() {
                let scanned = scan_dir_entries(io, &hub.dir, &mut hub.json_index, true, &matches);
                push_scanned_entries(
                    &mut entries,
                    "CURRENT FOLDER",
                    scanned,
                    io,
                    Some(&mut seen_quick),
                );
            }
        }

        // Give the directory being browsed priority over library roots.
        let directory = hub.tab.has_dir_browser().then(|| {
            scan_dir_entries(
                io,
                &hub.dir,
                &mut hub.json_index,
                hub.tab == FileHubTab::Browse,
                &matches,
            )
        });

        // Discovered Filter Groove Banks and external PresetCatalog library on Import tab.
        if hub.tab == FileHubTab::Import {
            let mut seen_banks = HashSet::new();
            let mut push_bank = |path: PathBuf, active: bool| {
                if !io.is_file(&path) {
                    return;
                }
                let canon = io.canonicalize(&path).unwrap_or_else(|_| path.clone());
                if !seen_banks.insert(canon) {
                    return;
                }
                let label = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("filter_grooves.json")
                    .to_string();
                let parent = path
                    .parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                let detail = if active {
                    format!(
                        "Active bank ({} grooves) · {parent}",
                        self.filter_grooves().len()
                    )
                } else {
                    parent
                };
                if matches(&label, &detail) || matches("groove bank", &detail) {
                    entries.push(FileHubEntry {
                        section: "FILTER GROOVE BANKS",
                        kind: FileEntryKind::FilterGrooveBank,
                        label,
                        detail,
                        path,
                        preset_id: None,
                    });
                }
            };
            if let Some(active_src) = self.filter_grooves().source_path() {
                push_bank(active_src.to_path_buf(), true);
            }
            for root in self.filter_groove_search_roots() {
                if let Ok(mut found) = io.read_dir(&root) {
                    found.sort_by(|a, b| a.file_name.cmp(&b.file_name));
                    for entry in found {
                        if entry.is_file
                            && entry
                                .path
                                .extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
                            && hub.json_index.entry_kind(io, &entry.path)
                                == FileEntryKind::FilterGrooveBank
                        {
                            push_bank(entry.path, false);
                        }
                    }
                }
            }

            for preset in self.presets().entries() {
                let cat = preset.category.as_deref().unwrap_or(&preset.id);
                let detail = format!("Rack ({}z) · {cat}", preset.patch.zones.len());
                if matches(&preset.name, &detail) || matches(&preset.id, &detail) {
                    entries.push(FileHubEntry {
                        section: "PRESET LIBRARY",
                        kind: FileEntryKind::RackPreset,
                        label: preset.name.clone(),
                        detail,
                        path: preset.path.clone(),
                        preset_id: Some(preset.id.clone()),
                    });
                }
            }
        }

        // Dedicated directory listing for Browse and Import tabs.
        if let Some(scanned) = directory {
            let sec = if hub.tab == FileHubTab::Import {
                SECTION_IMPORT_FILES
            } else {
                SECTION_FILES
            };
            if let Some(parent) = hub.dir.parent() {
                if query.is_empty() {
                    entries.push(FileHubEntry {
                        section: sec,
                        kind: FileEntryKind::ParentDir,
                        label: ".. (Parent Directory)".into(),
                        detail: parent.display().to_string(),
                        path: parent.to_path_buf(),
                        preset_id: None,
                    });
                }
            }
            push_scanned_entries(&mut entries, sec, scanned, io, None);
        }

        hub.entries = entries;
        if hub.entries.is_empty() {
            hub.cursor = 0;
        } else {
            hub.cursor = hub.cursor.min(hub.entries.len() - 1);
        }
        // Warm preview cache for currently highlighted entry.
        self.warm_file_hub_preview(hub);
    }

    /// Navigate into `target` directory, clearing any filter and landing the cursor on the
    /// first real entry inside the directory section (or `..` if the folder is empty).
    fn navigate_file_hub_dir(&self, hub: &mut FileHubState, target: PathBuf) {
        hub.invalidate_listing();
        hub.dir = target;
        hub.query.clear();
        hub.input.finish_search();
        self.refresh_file_hub_entries(hub);
        hub.cursor = first_dir_entry_cursor(&hub.entries);
        self.warm_file_hub_preview(hub);
    }

    /// Navigate up to the parent directory and restore focus onto the subdirectory just exited.
    fn navigate_file_hub_parent(&self, hub: &mut FileHubState) {
        let Some(parent) = hub.dir.parent().map(Path::to_path_buf) else {
            return;
        };
        let exited_dir = hub.dir.clone();
        let exited_canon = self
            .host_io()
            .canonicalize(&exited_dir)
            .unwrap_or_else(|_| exited_dir.clone());
        hub.invalidate_listing();
        hub.dir = parent;
        hub.query.clear();
        hub.input.finish_search();
        self.refresh_file_hub_entries(hub);
        let restored = hub.entries.iter().position(|e| {
            matches!(e.kind, FileEntryKind::Dir | FileEntryKind::Bundle)
                && (e.path == exited_dir
                    || self
                        .host_io()
                        .canonicalize(&e.path)
                        .is_ok_and(|c| c == exited_canon))
        });
        hub.cursor = restored.unwrap_or_else(|| first_dir_entry_cursor(&hub.entries));
        self.warm_file_hub_preview(hub);
    }

    pub(super) fn warm_file_hub_preview(&self, hub: &mut FileHubState) {
        hub.cache_preview(self.file_row_preview(hub, hub.cursor));
    }

    pub(crate) fn file_row_preview(&self, hub: &FileHubState, row: usize) -> Option<String> {
        hub.entries
            .get(row)
            .filter(|entry| hub.tab.is_list_tab() && !hub.preview_cache.contains_key(&entry.path))
            .map(|entry| self.preview_file_hub_entry(entry, &hub.json_index))
    }

    fn preview_file_hub_entry(&self, entry: &FileHubEntry, index: &JsonIndex) -> String {
        if let Some(id) = entry.preset_id.as_deref() {
            if let Some(p) = self.presets().find(id) {
                let cat = p.category.as_deref().unwrap_or(&p.id);
                return format!(
                    "Rack Preset ({}z) · \"{}\" [{}] · {}",
                    p.patch.zones.len(),
                    p.name,
                    cat,
                    p.path.display()
                );
            }
        }
        if let Some(summary) = index.summaries.get(&entry.path) {
            return json_preview(&entry.path, summary.as_ref());
        }
        peek_file_preview(self.io.as_ref(), &entry.path, entry.kind)
    }

    pub(super) fn handle_file_hub_browse_key(
        &mut self,
        hub: &mut FileHubState,
        key: KeyEvent,
    ) -> Result<Outcome> {
        use crate::commands::browser::FileVerb;
        match FileVerb::resolve(hub.tab, key) {
            Some(FileVerb::PreviousTab) => {
                let prev = hub.tab.cycle(-1);
                self.switch_file_hub_tab(hub, prev);
            }
            Some(FileVerb::NextTab) => {
                let next = hub.tab.cycle(1);
                self.switch_file_hub_tab(hub, next);
            }
            Some(FileVerb::Reload) => {
                let out = self.apply(Action::ReloadPresets)?;
                hub.invalidate_listing();
                self.refresh_file_hub_entries(hub);
                return Ok(out);
            }
            Some(FileVerb::Home) => {
                if let Some(home) = self.io.home_dir().filter(|p| self.io.is_dir(p)) {
                    self.set_status(format!("Browsing home · {}", home.display()));
                    self.navigate_file_hub_dir(hub, home);
                } else {
                    self.set_status("Home directory unavailable");
                }
            }
            Some(FileVerb::Project) => {
                let root = self.document().asset_base().clone();
                self.set_status(format!("Browsing project folder · {}", root.display()));
                self.navigate_file_hub_dir(hub, root);
            }
            Some(FileVerb::Parent) => {
                self.navigate_file_hub_parent(hub);
            }
            Some(FileVerb::Open) => {
                if let Some(entry) = hub.entries.get(hub.cursor).cloned() {
                    match entry.kind {
                        FileEntryKind::NewProject => return self.request_new_project(),
                        FileEntryKind::ParentDir => {
                            self.navigate_file_hub_parent(hub);
                        }
                        FileEntryKind::Dir => {
                            if hub.tab == FileHubTab::Quick {
                                hub.tab = FileHubTab::Browse;
                            }
                            self.navigate_file_hub_dir(hub, entry.path);
                        }
                        FileEntryKind::Bundle => {
                            return self
                                .request_open_project(PortableBundle::project_path(&entry.path));
                        }
                        FileEntryKind::Take => {
                            return self.apply(Action::LoadTake { path: entry.path });
                        }
                        FileEntryKind::RackPreset => {
                            if let Some(preset_id) = entry.preset_id.as_deref() {
                                if let Some(catalog_entry) = self.presets().find(preset_id) {
                                    let preset = catalog_entry.to_preset();
                                    return self.load_file_hub_preset(preset);
                                }
                            }
                            return self.import_file_hub_asset(&entry.path);
                        }
                        FileEntryKind::ExternalImport(_) => {
                            return self.request_open_project(entry.path);
                        }
                        FileEntryKind::Project
                        | FileEntryKind::Example
                        | FileEntryKind::FilterGrooveBank
                        | FileEntryKind::MidiProfile
                        | FileEntryKind::Json => {
                            return self.import_file_hub_asset(&entry.path);
                        }
                    }
                }
            }
            None => {}
        }
        Ok(Outcome::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_io::MemoryHostIo;
    use cadence_core::material::Project;
    use std::sync::Arc;

    #[test]
    fn a_bank_beyond_the_listing_budget_still_opens_on_selection() {
        use cadence_core::filter_patterns::{FilterEnvPreset, FilterGrooveCatalog};
        let io = Arc::new(MemoryHostIo::new("/studio"));
        for i in 0..JsonIndex::MAX_PROBES {
            io.insert_file(format!("/studio/entry-{i}.json"), b"{}");
        }
        let groove = FilterEnvPreset::neutral(3);
        io.insert_filter_grooves_file(
            "/studio/pulse.json",
            FilterGrooveCatalog::from_grooves(vec![groove.clone()]).unwrap(),
        );
        io.insert_filter_grooves_file(
            "/studio/presets/extra.grooves.json",
            FilterGrooveCatalog::from_grooves(vec![FilterEnvPreset::neutral(5)]).unwrap(),
        );
        let mut app =
            App::new_with_host_io(Project::demo(), "/studio/song.json".into(), io).unwrap();
        app.apply(crate::FileHubTarget::Tab(FileHubTab::Browse))
            .unwrap();
        app.press_key("End").unwrap();
        let hub = app.overlays().file_hub().unwrap();
        assert_eq!(hub.entries[hub.cursor].label, "pulse.json");
        assert_eq!(hub.entries[hub.cursor].kind, FileEntryKind::Json);
        app.press_key("Enter").unwrap();
        assert_eq!(app.filter_grooves().grooves(), &[groove]);
        app.apply(crate::FileHubTarget::Tab(FileHubTab::Import))
            .unwrap();
        let hub = app.overlays().file_hub().unwrap();
        assert!(hub.entries.iter().any(|entry| {
            entry.label == "extra.grooves.json" && entry.kind == FileEntryKind::FilterGrooveBank
        }));
    }

    #[test]
    fn quick_open_uses_installed_examples_outside_the_working_directory() {
        let io = Arc::new(MemoryHostIo::new("/scratch"));
        let project = PathBuf::from("/install/share/cadence/examples/demo/project.json");
        io.set_bundled_root("/install/share/cadence");
        io.insert_document(&project, Project::demo(), LiveFlags::default());
        io.insert_file("/scratch/examples/other/project.json", b"{}");
        let mut app =
            App::new_with_host_io(Project::empty(), PathBuf::from("/music/session.json"), io)
                .unwrap();
        app.apply(crate::FileHubTarget::Tab(FileHubTab::Quick))
            .unwrap();
        let paths = app
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .filter(|entry| entry.kind == FileEntryKind::Example)
            .map(|entry| &entry.path)
            .collect::<Vec<_>>();
        assert_eq!(paths, [&project]);
    }

    #[test]
    fn recent_project_json_labels_include_parent_directory() {
        assert_eq!(
            recent_project_label(Path::new("/project.json")),
            "project.json"
        );
        assert_eq!(
            recent_project_label(Path::new("project.json")),
            "project.json"
        );
        assert_eq!(
            recent_project_label(Path::new("/songs/midnight-pulse/project.json")),
            "midnight-pulse/project.json"
        );

        let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
        let pulse_path = PathBuf::from("/virtual/songs/midnight-pulse/project.json");
        let cathedral_path = PathBuf::from("/virtual/songs/glass-cathedral/project.json");
        let standalone_path = PathBuf::from("/virtual/songs/acid-jam.json");
        io.insert_file(&pulse_path, b"{}");
        io.insert_file(&cathedral_path, b"{}");
        io.insert_file(&standalone_path, b"{}");

        let mut app = App::new_with_host_io(
            Project::demo(),
            PathBuf::from("/virtual/studio/active.json"),
            Arc::clone(&io) as Arc<dyn HostIo>,
        )
        .unwrap();
        app.apply_config(cadence_core::config::UserConfig {
            recent_projects: vec![pulse_path, cathedral_path, standalone_path],
            ..app.config().clone()
        })
        .unwrap();
        app.apply(crate::FileHubTarget::Tab(FileHubTab::Quick))
            .unwrap();

        let recent_labels: Vec<String> = app
            .overlays()
            .file_hub()
            .expect("file hub")
            .entries
            .iter()
            .filter(|e| e.section == "RECENT")
            .map(|e| e.label.clone())
            .collect();
        assert_eq!(
            recent_labels,
            vec![
                "midnight-pulse/project.json",
                "glass-cathedral/project.json",
                "acid-jam.json",
            ]
        );
    }

    #[test]
    fn project_preview_counts_nodes_from_current_schema() {
        let io = MemoryHostIo::new("/virtual/studio");
        let demo = Project::demo();
        let expected_nodes = demo.nodes.len();
        assert!(expected_nodes > 0);
        let path = PathBuf::from("/virtual/studio/demo.json");
        io.insert_document(&path, demo, LiveFlags::default());

        let preview = peek_file_preview(&io, &path, FileEntryKind::Project);
        assert!(
            preview.contains(&format!("{expected_nodes} nodes")),
            "FileHub preview must report node count: {preview}"
        );
    }
}
