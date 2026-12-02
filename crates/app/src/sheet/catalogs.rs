//! `FilterList` `SheetSession` builders (`Browser`, `FileHub`, `TakeJournal`,
//! non-Ex Action Palette, and categorized `Help`).

use super::{FilePromptKind, FilterItem, FilterItemPayload, SheetBody, SheetKind, SheetSession};
use crate::action::Action;
use crate::commands::{self, CommandCategory};
use crate::host_io::HostIo;
use cadence_core::config::UserConfig;
use cadence_core::graph::{NodeId, Project};
use std::path::Path;

fn is_native_project_path(path: &Path) -> bool {
    path.is_dir()
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                ext.eq_ignore_ascii_case("cadence")
                    || ext.eq_ignore_ascii_case("json")
                    || ext.eq_ignore_ascii_case(cadence_core::bundle::BUNDLE_EXTENSION)
            })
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
            all_items.push(FilterItem {
                title: p.name,
                subtitle: p.path.to_string_lossy().into_owned(),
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
    }
}

/// Build `g -> o` Project Open / Save / Bundle / Export / Recent Sheet (List-Focused).
pub fn build_file_hub_sheet(project_path: Option<&Path>, config: &UserConfig) -> SheetSession {
    let save_subtitle = project_path
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Choose save destination…".into());
    let mut all_items = vec![
        FilterItem {
            title: "Open Project…".into(),
            subtitle: "Choose a .cadence, .json, or .cadpkg file".into(),
            badge: "OPEN".into(),
            root: None,
            category: None,
            payload: FilterItemPayload::FilePrompt(FilePromptKind::OpenProject),
        },
        FilterItem {
            title: "Save Project".into(),
            subtitle: save_subtitle,
            badge: "SAVE".into(),
            root: None,
            category: None,
            payload: FilterItemPayload::FileAction(Action::Save {
                path: project_path.map(Path::to_path_buf),
            }),
        },
        FilterItem {
            title: "Save Project As…".into(),
            subtitle: "Choose a new .cadence.json path".into(),
            badge: "SAVE AS".into(),
            root: None,
            category: None,
            payload: FilterItemPayload::FilePrompt(FilePromptKind::SaveProjectAs),
        },
        FilterItem {
            title: "Save Portable Bundle…".into(),
            subtitle: format!(
                "Choose folder for .{}/",
                cadence_core::bundle::BUNDLE_EXTENSION
            ),
            badge: "BUNDLE".into(),
            root: None,
            category: None,
            payload: FilterItemPayload::FilePrompt(FilePromptKind::SaveBundleFolder),
        },
        FilterItem {
            title: "Export Master WAV…".into(),
            subtitle: "Choose stereo WAV output path".into(),
            badge: "EXPORT".into(),
            root: None,
            category: None,
            payload: FilterItemPayload::FilePrompt(FilePromptKind::ExportWav { stems: false }),
        },
        FilterItem {
            title: "Export Stems WAV…".into(),
            subtitle: "Choose base path for per-bus WAV stems".into(),
            badge: "STEMS".into(),
            root: None,
            category: None,
            payload: FilterItemPayload::FilePrompt(FilePromptKind::ExportWav { stems: true }),
        },
        FilterItem {
            title: "Import External Song…".into(),
            subtitle: "Import supported external song format".into(),
            badge: "IMPORT".into(),
            root: None,
            category: None,
            payload: FilterItemPayload::FilePrompt(FilePromptKind::ImportExternal),
        },
        FilterItem {
            title: "New Empty Project".into(),
            subtitle: "Untitled".into(),
            badge: "NEW".into(),
            root: None,
            category: None,
            payload: FilterItemPayload::FileAction(Action::New { title: None }),
        },
    ];
    for recent in &config.recent_projects {
        let is_external = !is_native_project_path(recent);
        let action = if is_external {
            Action::ImportExternal {
                path: recent.clone(),
            }
        } else {
            Action::Load {
                path: recent.clone(),
            }
        };
        all_items.push(FilterItem {
            title: recent
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Project".into()),
            subtitle: recent.to_string_lossy().into_owned(),
            badge: if is_external {
                "IMPORT".into()
            } else {
                "RECENT".into()
            },
            root: None,
            category: None,
            payload: FilterItemPayload::FileAction(action),
        });
    }
    SheetSession {
        kind: SheetKind::FileHub,
        title: "PROJECT FILES (go)".into(),
        tabs: vec!["Session & Recent".into()],
        active_tab: 0,
        body: SheetBody::FilterList {
            query: String::new(),
            query_focused: false,
            scopes: vec!["All".into()],
            active_scope: 0,
            all_items,
            selected: 0,
        },
        auto_audition: false,
    }
}

/// Build `g -> t` Take Journal Sheet (List-Focused) discovering `.take.jsonl` recordings.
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
                "{} · {} bars · {:.1} BPM · {} events",
                entry.name, entry.bars, bpm, entry.event_count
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
        tabs: vec!["Recorded Takes".into()],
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
    }
}

/// Build `:` / `Ctrl+Shift+p` Non-Ex Action Palette Sheet (Query-Focused) derived from `commands::COMMANDS`.
pub fn build_command_palette_sheet(project: &Project) -> SheetSession {
    let mut scopes = vec!["All".to_string()];
    scopes.extend(
        CommandCategory::ALL
            .into_iter()
            .map(|c| c.label().to_string()),
    );
    let all_items = commands::palette_entries(project)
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
    SheetSession {
        kind: SheetKind::CommandPalette,
        title: "ACTION PALETTE (:)".into(),
        tabs: vec!["Actions".into()],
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
    }
}

/// Build `?` Categorized Help & Keymap Reference Sheet (List-Focused) derived from `commands::COMMANDS`.
pub fn build_help_sheet() -> SheetSession {
    let mut scopes = vec!["All".to_string()];
    scopes.extend(
        CommandCategory::ALL
            .into_iter()
            .map(|c| c.label().to_string()),
    );
    let all_items = commands::help_entries()
        .into_iter()
        .map(|entry| {
            let badge = if entry.chord.is_empty() {
                "Palette".to_string()
            } else {
                entry.chord.to_string()
            };
            let title = if entry.chord.is_empty() {
                format!("{}  —  {}", entry.title, entry.summary)
            } else {
                format!("{}  —  {}", entry.chord, entry.summary)
            };
            FilterItem {
                title,
                subtitle: format!("{} · {}", entry.category.label(), entry.scope),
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
        tabs: vec!["All Shortcuts".into()],
        active_tab: 0,
        body: SheetBody::FilterList {
            query: String::new(),
            query_focused: false,
            scopes,
            active_scope: 0,
            all_items,
            selected: 0,
        },
        auto_audition: false,
    }
}
