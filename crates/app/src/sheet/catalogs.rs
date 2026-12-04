//! `FilterList` `SheetSession` builders (`Browser`, 5-tab keyboard-native `FileHub`,
//! `TakeJournal`, non-Ex Action Palette, and categorized multi-tab `Help`).

use super::{
    pluralize, FilePromptKind, FilterItem, FilterItemPayload, SheetBody, SheetKind, SheetSession,
};
use crate::action::Action;
use crate::commands::{self, CommandCategory, CommandIntent};
use crate::host_io::HostIo;
use cadence_core::bundle::BUNDLE_EXTENSION;
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::is_filter_groove_bank_path;
use cadence_core::graph::{CurveSpec, EuclidSpec, NodeBody, NodeId, NotesSpec, Project};
use cadence_core::mixer::{
    ChorusPatch, CompressorPatch, DelayPatch, EqPatch, LimiterPatch, ReverbPatch,
};
use cadence_core::rack::{
    DriveModule, EnvModule, FilterModule, LfoModule, LoFiModule, NoiseModule, ResonatorModule,
    SamplerModule, VcaModule, VcoModule,
};
use cadence_core::store::{is_native_project_path, DirEntryInfo};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const FILE_HUB_TAB_RECENT: usize = 0;
pub const FILE_HUB_TAB_BROWSE: usize = 1;
pub const FILE_HUB_TAB_SAVE_EXPORT: usize = 2;
pub const FILE_HUB_TAB_IMPORT: usize = 3;
pub const FILE_HUB_TAB_SESSION: usize = 4;

pub const FILE_HUB_TABS: [&str; 5] = [
    "Recent / Workspace",
    "Browse Folder",
    "Save / Export",
    "Import",
    "Session / Takes",
];

const EXTERNAL_SONG_EXTENSIONS: &[&str] = &["rbs", "mid", "midi"];
const MAX_WORKSPACE_PROJECTS: usize = 128;

/// True when `path` is a Cadence portable `.cadpkg` bundle directory.
#[inline]
pub fn is_bundle_dir_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case(BUNDLE_EXTENSION))
}

/// True when `path` has a supported external song format extension (`.rbs`, `.mid`, `.midi`).
#[inline]
pub fn is_external_song_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            EXTERNAL_SONG_EXTENSIONS
                .iter()
                .any(|cand| ext.eq_ignore_ascii_case(cand))
        })
}

/// True when a file looks like a non-project Cadence config, MIDI profile, preset, or groove bank JSON.
fn is_non_project_json_name(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower == "config.json"
        || lower == "cadence.config.json"
        || lower == "recovery.json"
        || lower == "package.json"
        || lower == "tsconfig.json"
        || lower.ends_with(".midi.json")
        || lower.ends_with(".grooves.json")
        || is_filter_groove_bank_path(path)
}

/// True when a directory entry is a native Cadence project file (`.cadence`, `.json`) or `.cadpkg` bundle.
pub fn is_workspace_project_entry(entry: &DirEntryInfo) -> bool {
    if entry.file_name.starts_with('.') {
        return false;
    }
    if entry.is_dir {
        return is_bundle_dir_path(&entry.path);
    }
    if !entry.is_file {
        return false;
    }
    let Some(ext) = entry.path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    if ext.eq_ignore_ascii_case("cadence") {
        return true;
    }
    ext.eq_ignore_ascii_case("json") && !is_non_project_json_name(&entry.path)
}

/// Build `g -> s` / `e -> b` Sample & Sub-Graph Preset Browser Sheet (List-Focused).
pub fn build_browser_sheet(
    active_tab: usize,
    target_sampler: Option<NodeId>,
    project_path: Option<&Path>,
    config: &UserConfig,
    io: &dyn HostIo,
) -> SheetSession {
    let tabs = vec!["Samples".into(), "Sub-Graph Presets".into()];
    let tab = active_tab.min(1);
    let mut all_items = Vec::new();
    if tab == 0 {
        for entry in io.discover_sample_entries(&[], project_path, config) {
            all_items.push(FilterItem {
                title: entry.name,
                subtitle: entry.label.clone(),
                badge: "WAV".into(),
                root: Some(entry.root),
                category: None,
                payload: FilterItemPayload::SamplePath {
                    label: entry.label,
                    path: entry.path,
                },
            });
        }
    } else {
        for p in io.discover_subgraph_presets(&[], project_path, config) {
            let node_summary = pluralize(p.preset.graph.nodes().len(), "node", "nodes");
            let wire_summary = pluralize(p.preset.graph.wires().len(), "wire", "wires");
            let subtitle = format!("{node_summary} · {wire_summary} · {}", p.path.display());
            all_items.push(FilterItem {
                title: p.name,
                subtitle,
                badge: p.category,
                root: Some(p.root),
                category: None,
                payload: FilterItemPayload::SubgraphPreset(p.preset),
            });
        }
    }

    SheetSession {
        kind: SheetKind::Browser { target_sampler },
        title: "BROWSER (gs)".into(),
        tabs,
        active_tab: tab,
        body: SheetBody::FilterList {
            query: String::new(),
            query_focused: false,
            scopes: vec![
                "All".into(),
                "Project".into(),
                "Factory".into(),
                "User".into(),
            ],
            active_scope: 0,
            all_items,
            selected: 0,
        },
        auto_audition: true,
        browse_dir: PathBuf::new(),
    }
}

/// Build `g -> o` 5-Tab Keyboard-Native `FileHub` Sheet at Tab `[1] Recent / Workspace`
/// without host I/O (used by callers without a `HostIo` handle; switching tabs or calling
/// [`build_file_hub_sheet_with_io`] hydrates directory listings via `HostIo::read_dir`).
pub fn build_file_hub_sheet(project_path: Option<&Path>, config: &UserConfig) -> SheetSession {
    let browse_dir = project_path
        .and_then(|p| if p.is_dir() { Some(p) } else { p.parent() })
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let all_items = build_file_hub_recent_items(project_path, config, None);
    make_file_hub_session(FILE_HUB_TAB_RECENT, browse_dir, all_items)
}

/// Build `g -> o` 5-Tab Keyboard-Native `FileHub` Sheet backed strictly by [`HostIo::read_dir`].
///
/// Tabs:
/// - `[1]` `Recent / Workspace`: recents + workspace `.cadence`/`.json`/`.cadpkg` discovery
/// - `[2]` `Browse Folder`: keyboard-native directory explorer (`j/k`, `Enter`, `Backspace`, `/`, `[F]`)
/// - `[3]` `Save / Export`: Save, Save As, Portable Bundle, Export Mix WAV, Export Stems WAV
/// - `[4]` `Import`: keyboard-native external song browser (`.rbs`/`.mid`) + `[F]` system dialog
/// - `[5]` `Session / Takes`: Take Journal jump, discovered `.take.jsonl` recordings & session info
pub fn build_file_hub_sheet_with_io(
    tab: usize,
    project_path: Option<&Path>,
    config: &UserConfig,
    browse_dir: Option<&Path>,
    io: &dyn HostIo,
) -> SheetSession {
    let active_tab = tab.min(FILE_HUB_TABS.len() - 1);
    let resolved_dir = resolve_browse_dir(browse_dir, project_path, io);
    let all_items = match active_tab {
        FILE_HUB_TAB_RECENT => build_file_hub_recent_items(project_path, config, Some(io)),
        FILE_HUB_TAB_BROWSE => build_file_hub_browse_items(&resolved_dir, io),
        FILE_HUB_TAB_SAVE_EXPORT => build_file_hub_save_export_items(project_path),
        FILE_HUB_TAB_IMPORT => build_file_hub_import_items(&resolved_dir, io),
        _ => build_file_hub_session_items(project_path, io),
    };
    make_file_hub_session(active_tab, resolved_dir, all_items)
}

fn make_file_hub_session(
    active_tab: usize,
    browse_dir: PathBuf,
    all_items: Vec<FilterItem>,
) -> SheetSession {
    SheetSession {
        kind: SheetKind::FileHub,
        title: "FILE HUB (go)".into(),
        tabs: FILE_HUB_TABS.iter().map(|&t| t.to_string()).collect(),
        active_tab,
        body: SheetBody::FilterList {
            query: String::new(),
            query_focused: false,
            scopes: Vec::new(),
            active_scope: 0,
            all_items,
            selected: 0,
        },
        auto_audition: false,
        browse_dir,
    }
}

fn project_container_dir(proj: &Path, io: &dyn HostIo) -> Option<PathBuf> {
    let mut dir = if io.is_dir(proj) {
        proj
    } else {
        proj.parent()?
    };
    if is_bundle_dir_path(dir) {
        if let Some(outer) = dir.parent().filter(|p| !p.as_os_str().is_empty()) {
            dir = outer;
        }
    }
    (!dir.as_os_str().is_empty()).then(|| dir.to_path_buf())
}

fn resolve_browse_dir(
    requested: Option<&Path>,
    project_path: Option<&Path>,
    io: &dyn HostIo,
) -> PathBuf {
    if let Some(req) = requested.filter(|p| !p.as_os_str().is_empty()) {
        if io.is_dir(req) {
            return io.canonicalize(req).unwrap_or_else(|_| req.to_path_buf());
        }
    }
    if let Some(dir) = project_path
        .and_then(|proj| project_container_dir(proj, io))
        .filter(|d| io.is_dir(d))
    {
        return io.canonicalize(&dir).unwrap_or(dir);
    }
    if let Ok(cwd) = io.current_dir() {
        return cwd;
    }
    io.home_dir().unwrap_or_else(|| PathBuf::from("."))
}

fn build_file_hub_recent_items(
    project_path: Option<&Path>,
    config: &UserConfig,
    io: Option<&dyn HostIo>,
) -> Vec<FilterItem> {
    let mut items = Vec::new();
    let mut seen = BTreeSet::new();

    for recent in &config.recent_projects {
        let key = io
            .and_then(|h| h.canonicalize(recent).ok())
            .unwrap_or_else(|| recent.clone());
        if !seen.insert(key) {
            continue;
        }
        let is_external = is_external_song_file(recent)
            || (!is_bundle_dir_path(recent) && !is_native_project_path(recent));
        let action = if is_external {
            Action::ImportExternal {
                path: recent.clone(),
            }
        } else {
            Action::Load {
                path: recent.clone(),
            }
        };
        let badge = if is_external {
            "IMPORT"
        } else if is_bundle_dir_path(recent) {
            "RECENT BUNDLE"
        } else {
            "RECENT"
        };
        items.push(FilterItem {
            title: recent
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Project".into()),
            subtitle: recent.to_string_lossy().into_owned(),
            badge: badge.into(),
            root: None,
            category: Some("Recent"),
            payload: FilterItemPayload::FileAction(action),
        });
    }

    if let Some(io) = io {
        let mut scan_dirs = Vec::new();
        if let Some(dir) = project_path.and_then(|proj| project_container_dir(proj, io)) {
            scan_dirs.push(dir);
        }
        if let Ok(cwd) = io.current_dir() {
            let examples = cwd.join("examples");
            scan_dirs.push(cwd);
            if io.is_dir(&examples) {
                scan_dirs.push(examples);
            }
        }

        let mut visited_dirs = BTreeSet::new();
        for dir in scan_dirs {
            if items.len() >= MAX_WORKSPACE_PROJECTS || !io.is_dir(&dir) {
                continue;
            }
            let dir_key = io.canonicalize(&dir).unwrap_or_else(|_| dir.clone());
            if !visited_dirs.insert(dir_key) {
                continue;
            }
            let Ok(mut entries) = io.read_dir(&dir) else {
                continue;
            };
            entries.sort_by(|a, b| a.file_name.cmp(&b.file_name));
            for entry in entries {
                if items.len() >= MAX_WORKSPACE_PROJECTS {
                    break;
                }
                if !is_workspace_project_entry(&entry) {
                    continue;
                }
                let file_key = io
                    .canonicalize(&entry.path)
                    .unwrap_or_else(|_| entry.path.clone());
                if !seen.insert(file_key) {
                    continue;
                }
                let badge = if entry.is_dir { "BUNDLE" } else { "WORKSPACE" };
                items.push(FilterItem {
                    title: entry.file_name,
                    subtitle: entry.path.to_string_lossy().into_owned(),
                    badge: badge.into(),
                    root: None,
                    category: Some("Workspace"),
                    payload: FilterItemPayload::FileAction(Action::Load { path: entry.path }),
                });
            }
        }
    }

    items.push(FilterItem {
        title: "New Empty Project".into(),
        subtitle: "Start a fresh untitled project using configured defaults".into(),
        badge: "NEW".into(),
        root: None,
        category: Some("Session"),
        payload: FilterItemPayload::FileAction(Action::New { title: None }),
    });
    items.push(FilterItem {
        title: "Open via System File Dialog [F]".into(),
        subtitle: "Opt-in native OS file dialog for .cadence, .json, or .cadpkg".into(),
        badge: "FINDER".into(),
        root: None,
        category: Some("Session"),
        payload: FilterItemPayload::FilePrompt(FilePromptKind::OpenProject),
    });
    items
}

fn build_file_hub_browse_items(browse_dir: &Path, io: &dyn HostIo) -> Vec<FilterItem> {
    let mut items = Vec::new();
    if let Some(parent) = browse_dir.parent().filter(|p| *p != browse_dir) {
        items.push(FilterItem {
            title: "..".into(),
            subtitle: format!("Parent folder · {}", parent.display()),
            badge: "UP".into(),
            root: None,
            category: Some("Folder"),
            payload: FilterItemPayload::Directory(parent.to_path_buf()),
        });
    }

    if let Ok(entries) = io.read_dir(browse_dir) {
        let mut dirs: Vec<DirEntryInfo> = Vec::new();
        let mut bundles: Vec<DirEntryInfo> = Vec::new();
        let mut files: Vec<DirEntryInfo> = Vec::new();

        for entry in entries {
            if entry.file_name.starts_with('.') {
                continue;
            }
            if entry.is_dir {
                if is_bundle_dir_path(&entry.path) {
                    bundles.push(entry);
                } else {
                    dirs.push(entry);
                }
            } else if entry.is_file
                && (is_workspace_project_entry(&entry) || is_external_song_file(&entry.path))
            {
                files.push(entry);
            }
        }

        dirs.sort_by(|a, b| a.file_name.cmp(&b.file_name));
        bundles.sort_by(|a, b| a.file_name.cmp(&b.file_name));
        files.sort_by(|a, b| a.file_name.cmp(&b.file_name));

        for entry in dirs {
            items.push(FilterItem {
                title: format!("{}/", entry.file_name),
                subtitle: entry.path.to_string_lossy().into_owned(),
                badge: "DIR".into(),
                root: None,
                category: Some("Folder"),
                payload: FilterItemPayload::Directory(entry.path),
            });
        }
        for entry in bundles {
            items.push(FilterItem {
                title: entry.file_name,
                subtitle: format!("Portable bundle · {}", entry.path.display()),
                badge: "BUNDLE".into(),
                root: None,
                category: Some("Project"),
                payload: FilterItemPayload::FileAction(Action::Load { path: entry.path }),
            });
        }
        for entry in files {
            let is_ext = is_external_song_file(&entry.path);
            let (badge, action) = if is_ext {
                (
                    "IMPORT",
                    Action::ImportExternal {
                        path: entry.path.clone(),
                    },
                )
            } else {
                (
                    "PROJECT",
                    Action::Load {
                        path: entry.path.clone(),
                    },
                )
            };
            items.push(FilterItem {
                title: entry.file_name,
                subtitle: entry.path.to_string_lossy().into_owned(),
                badge: badge.into(),
                root: None,
                category: Some("Project"),
                payload: FilterItemPayload::FileAction(action),
            });
        }
    }

    items.push(FilterItem {
        title: "Open via System File Dialog [F]".into(),
        subtitle: format!(
            "Launch native OS picker (currently browsing {})",
            browse_dir.display()
        ),
        badge: "FINDER".into(),
        root: None,
        category: Some("Dialog"),
        payload: FilterItemPayload::FilePrompt(FilePromptKind::OpenProject),
    });
    items
}

fn build_file_hub_save_export_items(project_path: Option<&Path>) -> Vec<FilterItem> {
    let save_subtitle = project_path
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            "Choose save destination (prompts Save As for untitled projects)".into()
        });
    vec![
        FilterItem {
            title: "Save Project".into(),
            subtitle: save_subtitle,
            badge: "SAVE".into(),
            root: None,
            category: Some("Save"),
            payload: FilterItemPayload::FileAction(Action::Save {
                path: project_path.map(Path::to_path_buf),
            }),
        },
        FilterItem {
            title: "Save Project As".into(),
            subtitle: "Choose a new .cadence or .json project path".into(),
            badge: "SAVE AS".into(),
            root: None,
            category: Some("Save"),
            payload: FilterItemPayload::FilePrompt(FilePromptKind::SaveProjectAs),
        },
        FilterItem {
            title: format!("Save Portable Bundle (.{BUNDLE_EXTENSION})"),
            subtitle: format!(
                "Package project and all referenced samples into a .{BUNDLE_EXTENSION}/ directory"
            ),
            badge: "BUNDLE".into(),
            root: None,
            category: Some("Save"),
            payload: FilterItemPayload::FilePrompt(FilePromptKind::SaveBundleFolder),
        },
        FilterItem {
            title: "Export Mix WAV".into(),
            subtitle: "Render stereo master arrangement offline to WAV".into(),
            badge: "WAV".into(),
            root: None,
            category: Some("Export"),
            payload: FilterItemPayload::FilePrompt(FilePromptKind::ExportWav { stems: false }),
        },
        FilterItem {
            title: "Export Stems WAV".into(),
            subtitle: "Render separate per-bus stereo WAV stems offline".into(),
            badge: "STEMS".into(),
            root: None,
            category: Some("Export"),
            payload: FilterItemPayload::FilePrompt(FilePromptKind::ExportWav { stems: true }),
        },
        FilterItem {
            title: "New Empty Project".into(),
            subtitle: "Start a fresh untitled project".into(),
            badge: "NEW".into(),
            root: None,
            category: Some("Session"),
            payload: FilterItemPayload::FileAction(Action::New { title: None }),
        },
    ]
}

fn build_file_hub_import_items(browse_dir: &Path, io: &dyn HostIo) -> Vec<FilterItem> {
    let mut items = Vec::new();
    if let Some(parent) = browse_dir.parent().filter(|p| *p != browse_dir) {
        items.push(FilterItem {
            title: "..".into(),
            subtitle: format!("Parent folder · {}", parent.display()),
            badge: "UP".into(),
            root: None,
            category: Some("Folder"),
            payload: FilterItemPayload::Directory(parent.to_path_buf()),
        });
    }

    if let Ok(entries) = io.read_dir(browse_dir) {
        let mut dirs: Vec<DirEntryInfo> = Vec::new();
        let mut songs: Vec<DirEntryInfo> = Vec::new();
        for entry in entries {
            if entry.file_name.starts_with('.') {
                continue;
            }
            if entry.is_dir && !is_bundle_dir_path(&entry.path) {
                dirs.push(entry);
            } else if entry.is_file && is_external_song_file(&entry.path) {
                songs.push(entry);
            }
        }
        dirs.sort_by(|a, b| a.file_name.cmp(&b.file_name));
        songs.sort_by(|a, b| a.file_name.cmp(&b.file_name));

        for entry in dirs {
            items.push(FilterItem {
                title: format!("{}/", entry.file_name),
                subtitle: entry.path.to_string_lossy().into_owned(),
                badge: "DIR".into(),
                root: None,
                category: Some("Folder"),
                payload: FilterItemPayload::Directory(entry.path),
            });
        }
        for entry in songs {
            let ext_badge = entry
                .path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_uppercase)
                .unwrap_or_else(|| "IMPORT".into());
            items.push(FilterItem {
                title: entry.file_name,
                subtitle: format!("Import external song · {}", entry.path.display()),
                badge: ext_badge,
                root: None,
                category: Some("Import"),
                payload: FilterItemPayload::FileAction(Action::ImportExternal { path: entry.path }),
            });
        }
    }

    items.push(FilterItem {
        title: "Import via System File Dialog [F]".into(),
        subtitle: "Open native OS picker to import .rbs or external song files".into(),
        badge: "FINDER".into(),
        root: None,
        category: Some("Dialog"),
        payload: FilterItemPayload::FilePrompt(FilePromptKind::ImportExternal),
    });
    items
}

fn build_file_hub_session_items(project_path: Option<&Path>, io: &dyn HostIo) -> Vec<FilterItem> {
    let takes = io.discover_takes(project_path);
    let mut items = vec![
        FilterItem {
            title: "Open Take Journal".into(),
            subtitle: format!(
                "Inspect and replay {} in the dedicated Take Journal sheet",
                pluralize(takes.len(), "recorded take", "recorded takes")
            ),
            badge: "gt".into(),
            root: None,
            category: Some("Takes"),
            payload: FilterItemPayload::OpenTakeJournal,
        },
        FilterItem {
            title: "Song Properties".into(),
            subtitle:
                "Edit project title, tempo, meter, key, scale, swing, end rule, and start section"
                    .into(),
            badge: "gP".into(),
            root: None,
            category: Some("Session"),
            payload: FilterItemPayload::OpenSongProperties,
        },
    ];

    for entry in takes {
        let bpm = f32::from(entry.bpm_tenths as u16) / 10.0;
        let subtitle = format!(
            "{} · {} · {:.1} BPM · {}",
            entry.name,
            pluralize(entry.bars as usize, "bar", "bars"),
            bpm,
            pluralize(entry.event_count, "event", "events")
        );
        let badge = if entry.event_count > 0 {
            format!("{} EV", entry.event_count)
        } else {
            format!("{}B", entry.bars)
        };
        items.push(FilterItem {
            title: entry.title.clone(),
            subtitle,
            badge,
            root: None,
            category: Some("Takes"),
            payload: FilterItemPayload::TakeEntry(entry),
        });
    }

    let doc_subtitle = match project_path {
        Some(path) => match io.file_len(path) {
            Ok(bytes) => format!("{} · {}", path.display(), format_byte_size(bytes)),
            Err(_) => path.display().to_string(),
        },
        None => "Unsaved in-memory project (Save via Tab [3] Save / Export)".into(),
    };
    items.push(FilterItem {
        title: "Active Project File".into(),
        subtitle: doc_subtitle,
        badge: "SESSION".into(),
        root: None,
        category: Some("Session"),
        payload: FilterItemPayload::FileAction(Action::Save {
            path: project_path.map(Path::to_path_buf),
        }),
    });

    items
}

/// Format a byte count into a concise human-readable unit (`B`, `KiB`, `MiB`).
pub fn format_byte_size(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;
    if bytes >= MIB {
        format!("{:.2} MiB", bytes as f64 / MIB as f64)
    } else if bytes >= KIB {
        format!("{:.1} KiB", bytes as f64 / KIB as f64)
    } else {
        format!("{bytes} B")
    }
}

/// Build `g -> t` Take Journal Sheet (List-Focused, single-tab hidden tab bar) discovering `.take.jsonl` recordings.
pub fn build_take_journal_sheet(project_path: Option<&Path>, io: &dyn HostIo) -> SheetSession {
    let all_items = io
        .discover_takes(project_path)
        .into_iter()
        .map(|entry| {
            let category = if entry.event_count > 0 {
                "Performance"
            } else {
                "Snapshots"
            };
            let bpm = f32::from(entry.bpm_tenths as u16) / 10.0;
            let subtitle = format!(
                "{} · {} · {:.1} BPM · {}",
                entry.name,
                pluralize(entry.bars as usize, "bar", "bars"),
                bpm,
                pluralize(entry.event_count, "event", "events")
            );
            let badge = if entry.event_count > 0 {
                format!("{} EV", entry.event_count)
            } else {
                format!("{}B", entry.bars)
            };
            FilterItem {
                title: entry.title.clone(),
                subtitle,
                badge,
                root: None,
                category: Some(category),
                payload: FilterItemPayload::TakeEntry(entry),
            }
        })
        .collect();

    SheetSession {
        kind: SheetKind::TakeJournal,
        title: "TAKE JOURNAL (gt)".into(),
        tabs: Vec::new(),
        active_tab: 0,
        body: SheetBody::FilterList {
            query: String::new(),
            query_focused: false,
            scopes: vec!["All".into(), "Performance".into(), "Snapshots".into()],
            active_scope: 0,
            all_items,
            selected: 0,
        },
        auto_audition: false,
        browse_dir: PathBuf::new(),
    }
}

/// Build `:` / `Ctrl+Shift+p` Non-Ex Action Palette Sheet (Query-Focused, single-tab hidden tab bar)
/// derived from `commands::COMMANDS` plus direct node creation and Song Properties entries.
pub fn build_command_palette_sheet(project: &Project) -> SheetSession {
    let mut scopes = vec!["All".to_string()];
    scopes.extend(
        CommandCategory::ALL
            .into_iter()
            .map(|c| c.label().to_string()),
    );
    let mut all_items: Vec<FilterItem> = commands::palette_entries(project)
        .into_iter()
        .map(|entry| FilterItem {
            title: entry.title,
            subtitle: entry.subtitle,
            badge: entry.badge,
            root: None,
            category: Some(entry.category.label()),
            payload: FilterItemPayload::Command(entry.intent),
        })
        .collect();

    // Expose direct Song Properties entry and first-class node creation actions in the palette.
    all_items.push(FilterItem {
        title: "Open Song Properties".into(),
        subtitle: "Edit project title, tempo, time signature, key, scale, swing, end rule, and start section".into(),
        badge: "gP".into(),
        root: None,
        category: Some(CommandCategory::Session.label()),
        payload: FilterItemPayload::OpenSongProperties,
    });

    let node_creations: [(&str, &str, &str, NodeBody); 19] = [
        (
            "New Filter Node",
            "Create a multi-mode ZDF Filter DSP node",
            "Filter",
            NodeBody::Filter(FilterModule::default()),
        ),
        (
            "New VCO Synth Node",
            "Create a bandlimited PolyBLEP VCO oscillator node",
            "VCO",
            NodeBody::Vco(VcoModule::default()),
        ),
        (
            "New Sampler Node",
            "Create a stereo audio Sampler voice node",
            "Sampler",
            NodeBody::Sampler(SamplerModule::default()),
        ),
        (
            "New Envelope Node",
            "Create an ADSR / Hold-Decay Envelope modulator node",
            "Env",
            NodeBody::Env(EnvModule::default()),
        ),
        (
            "New LFO Modulator Node",
            "Create a tempo-syncable LFO modulator node",
            "LFO",
            NodeBody::Lfo(LfoModule::default()),
        ),
        (
            "New Noise Generator Node",
            "Create a White / Pink Noise generator node",
            "Noise",
            NodeBody::Noise(NoiseModule::default()),
        ),
        (
            "New VCA Node",
            "Create a Voltage-Controlled Amplifier / Ring Modulator node",
            "VCA",
            NodeBody::Vca(VcaModule::default()),
        ),
        (
            "New Drive Saturator Node",
            "Create a Tape / HardClip / Fold Drive waveshaper node",
            "Drive",
            NodeBody::Drive(DriveModule::default()),
        ),
        (
            "New EQ Node",
            "Create a 3-band parametric Equalizer node",
            "EQ",
            NodeBody::Eq(EqPatch::default()),
        ),
        (
            "New Compressor Node",
            "Create a soft-knee dynamics Compressor node",
            "Comp",
            NodeBody::Compressor(CompressorPatch::default()),
        ),
        (
            "New Limiter Node",
            "Create a brickwall peak Limiter node",
            "Limiter",
            NodeBody::Limiter(LimiterPatch::default()),
        ),
        (
            "New Delay Node",
            "Create a tempo-sync stereo / ping-pong Delay node",
            "Delay",
            NodeBody::Delay(DelayPatch::default()),
        ),
        (
            "New Reverb Node",
            "Create a stereo algorithmic Reverb node",
            "Reverb",
            NodeBody::Reverb(ReverbPatch::default()),
        ),
        (
            "New Chorus Node",
            "Create a quadrature BBD Chorus node",
            "Chorus",
            NodeBody::Chorus(ChorusPatch::default()),
        ),
        (
            "New Resonator Node",
            "Create a physical-modeling modal Resonator node",
            "Resonator",
            NodeBody::Resonator(ResonatorModule::default()),
        ),
        (
            "New LoFi Node",
            "Create a bit-depth / sample-rate LoFi processor node",
            "LoFi",
            NodeBody::LoFi(LoFiModule::default()),
        ),
        (
            "New Notes Pattern Node",
            "Create a rational 960 PPQ polyphonic Notes generator node",
            "Notes",
            NodeBody::Notes(NotesSpec::default()),
        ),
        (
            "New Euclidean Rhythm Node",
            "Create a Bjorklund Euclidean rhythm generator node",
            "Euclid",
            NodeBody::Euclidean(EuclidSpec::default()),
        ),
        (
            "New Curve Automation Node",
            "Create a breakpoint Curve modulation generator node",
            "Curve",
            NodeBody::Curve(CurveSpec::default()),
        ),
    ];
    for (title, subtitle, name, body) in node_creations {
        all_items.push(FilterItem {
            title: title.into(),
            subtitle: subtitle.into(),
            badge: CommandCategory::Topology.label().into(),
            root: None,
            category: Some(CommandCategory::Topology.label()),
            payload: FilterItemPayload::Command(CommandIntent::Action(Action::CreateNode {
                name: name.into(),
                body,
                group: None,
            })),
        });
    }

    SheetSession {
        kind: SheetKind::CommandPalette,
        title: "ACTION PALETTE (:)".into(),
        tabs: Vec::new(),
        active_tab: 0,
        body: SheetBody::FilterList {
            query: String::new(),
            query_focused: true,
            scopes,
            active_scope: 0,
            all_items,
            selected: 0,
        },
        auto_audition: false,
        browse_dir: PathBuf::new(),
    }
}

/// Build `?` Categorized Help & Keymap Reference Sheet (List-Focused, SinglePane)
/// derived from `commands::COMMANDS` with zero pre-truncation / zero ellipsis.
pub fn build_help_sheet() -> SheetSession {
    build_help_sheet_for_tab(0)
}

/// Build `?` Help Sheet opened directly on category tab `tab` (`0 = All`, `1..=7 = CommandCategory::ALL`).
pub fn build_help_sheet_for_tab(tab: usize) -> SheetSession {
    let mut scopes = vec!["All".to_string()];
    scopes.extend(
        CommandCategory::ALL
            .into_iter()
            .map(|c| c.label().to_string()),
    );
    let active_scope = tab.min(scopes.len() - 1);

    let all_items = commands::help_entries()
        .into_iter()
        .map(|entry| {
            let badge = if entry.chord.is_empty() {
                "Palette".to_string()
            } else {
                entry.chord.to_string()
            };
            FilterItem {
                title: entry.title.to_string(),
                subtitle: entry.summary.to_string(),
                badge: badge.clone(),
                root: None,
                category: Some(entry.category.label()),
                payload: FilterItemPayload::HelpEntry {
                    chord: badge,
                    scope: entry.scope.into(),
                    summary: entry.summary.into(),
                },
            }
        })
        .collect();

    SheetSession {
        kind: SheetKind::Help,
        title: "KEYMAP & RADIAL CHORDS (?)".into(),
        tabs: Vec::new(),
        active_tab: active_scope,
        body: SheetBody::FilterList {
            query: String::new(),
            query_focused: false,
            scopes,
            active_scope,
            all_items,
            selected: 0,
        },
        auto_audition: false,
        browse_dir: PathBuf::new(),
    }
}
