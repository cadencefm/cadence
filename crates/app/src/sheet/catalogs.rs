//! `FilterList` and Macros `SheetSession` builders (`Browser`, `Macros`, `FileHub`,
//! `CommandPalette`, and `Help`).

use super::{
    FilterItem, FilterItemPayload, FormControl, FormFieldId, FormRow, SheetBody, SheetKind,
    SheetSession,
};
use crate::action::Action;
use crate::host_io::HostIo;
use cadence_core::config::UserConfig;
use cadence_core::graph::{NodeBody, NodeId, Project, SafeTag, SafeTagAllocator, ValueScale};
use std::path::{Path, PathBuf};

/// Build `g -> s` / `e -> b` Sample & Sub-Graph Preset Browser Sheet.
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

/// Build `g -> m` Macros Overview Sheet (`TaggedForm` of all project `Macro` nodes).
pub fn build_macros_sheet(project: &Project) -> SheetSession {
    let mut alloc = SafeTagAllocator::new();
    alloc.reserve(SafeTag::N);
    let mut rows = Vec::new();
    for (&nid, node) in project.graph.nodes() {
        if let NodeBody::Macro(mac) = &node.body {
            let Some(tag) = alloc.allocate(&node.name) else {
                break;
            };
            rows.push(FormRow {
                tag,
                field: FormFieldId::MacroValue(nid),
                label: node.name.clone(),
                control: FormControl::ContinuousBar {
                    norm: mac.value,
                    scale: ValueScale::Percent {
                        bipolar: mac.bipolar,
                    },
                    default_norm: 0.0,
                },
            });
        }
    }
    rows.push(FormRow {
        tag: SafeTag::N,
        field: FormFieldId::CreateMacro,
        label: "New Macro".into(),
        control: FormControl::Trigger {
            action_label: "+ Create Macro Node".into(),
        },
    });
    SheetSession {
        kind: SheetKind::Macros,
        title: "MACROS (gm)".into(),
        tabs: vec!["Project Macros".into()],
        active_tab: 0,
        body: SheetBody::TaggedForm {
            rows,
            focused: 0,
            text_edit: None,
        },
        auto_audition: false,
    }
}

/// Build `g -> o` Project Open / Save / Bundle / Export Sheet.
pub fn build_file_hub_sheet(project_path: Option<&Path>, config: &UserConfig) -> SheetSession {
    let save_path = project_path
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("project.cadence.json"));
    let mut all_items = vec![
        FilterItem {
            title: "Save Project".into(),
            subtitle: save_path.to_string_lossy().into_owned(),
            badge: "SAVE".into(),
            root: None,
            payload: FilterItemPayload::FileAction(Action::Save {
                path: Some(save_path),
            }),
        },
        FilterItem {
            title: "Save Portable Bundle".into(),
            subtitle: format!("project.{}/", cadence_core::bundle::BUNDLE_EXTENSION),
            badge: "BUNDLE".into(),
            root: None,
            payload: FilterItemPayload::FileAction(Action::SaveBundle {
                dir: PathBuf::from(format!(
                    "project.{}",
                    cadence_core::bundle::BUNDLE_EXTENSION
                )),
            }),
        },
        FilterItem {
            title: "Export Master WAV".into(),
            subtitle: "render.wav".into(),
            badge: "EXPORT".into(),
            root: None,
            payload: FilterItemPayload::FileAction(Action::Export {
                path: PathBuf::from("render.wav"),
                bars: None,
                stems: false,
            }),
        },
        FilterItem {
            title: "New Empty Project".into(),
            subtitle: "Untitled".into(),
            badge: "NEW".into(),
            root: None,
            payload: FilterItemPayload::FileAction(Action::New { title: None }),
        },
    ];
    for recent in &config.recent_projects {
        let is_rbs = recent
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("rbs"));
        let action = if is_rbs {
            Action::ImportRbs {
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
            badge: if is_rbs {
                "RBS".into()
            } else {
                "RECENT".into()
            },
            root: None,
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
            scopes: vec!["All".into()],
            active_scope: 0,
            all_items,
            selected: 0,
        },
        auto_audition: false,
    }
}

/// Build `:` Fuzzy Command & Exact-Action Palette Sheet.
pub fn build_command_palette_sheet(project: &Project) -> SheetSession {
    let all_items = vec![
        FilterItem {
            title: "Settings".into(),
            subtitle: "Open App Settings Sheet (g,)".into(),
            badge: ":settings".into(),
            root: None,
            payload: FilterItemPayload::OpenSheet(SheetKind::Settings),
        },
        FilterItem {
            title: "Devices".into(),
            subtitle: "Open Audio & MIDI Devices Sheet (gd)".into(),
            badge: ":devices".into(),
            root: None,
            payload: FilterItemPayload::OpenSheet(SheetKind::Devices),
        },
        FilterItem {
            title: "Undo".into(),
            subtitle: "Undo last edit (u)".into(),
            badge: ":undo".into(),
            root: None,
            payload: FilterItemPayload::CommandAction(Action::Undo),
        },
        FilterItem {
            title: "Redo".into(),
            subtitle: "Redo undone edit (U)".into(),
            badge: ":redo".into(),
            root: None,
            payload: FilterItemPayload::CommandAction(Action::Redo),
        },
        FilterItem {
            title: "Save Project".into(),
            subtitle: "Write project atomically to disk".into(),
            badge: ":w".into(),
            root: None,
            payload: FilterItemPayload::CommandAction(Action::Save { path: None }),
        },
        FilterItem {
            title: "New Macro".into(),
            subtitle: format!("Add Macro controller to '{}'", project.meta.title),
            badge: ":macro".into(),
            root: None,
            payload: FilterItemPayload::CreateMacro,
        },
    ];
    SheetSession {
        kind: SheetKind::CommandPalette,
        title: "COMMAND PALETTE (:)".into(),
        tabs: vec!["Commands".into()],
        active_tab: 0,
        body: SheetBody::FilterList {
            query: String::new(),
            scopes: vec!["All".into()],
            active_scope: 0,
            all_items,
            selected: 0,
        },
        auto_audition: false,
    }
}

/// Build `?` Searchable Keymap & Radial-Chord Reference Sheet.
pub fn build_help_sheet() -> SheetSession {
    let entries = [
        ("h j k l", "Cluster / Drawer", "Roam cluster sectors (frozen topology) or move drawer cursor"),
        ("H J K L", "Cluster / Drawer", "Step into sector and immediately commit recenter"),
        ("Enter", "Cluster / Drawer", "Commit recenter on neighbor; toggle Hub Leaf Drawer; toggle note"),
        ("Backspace", "Cluster / Radial", "Pop navigation history (Cluster); reset active petal to default (Radial)"),
        ("Tab", "Workspace / Jam", "Switch focus Cluster <-> Drawer; cycle synth target in Jam HUD"),
        ("Space", "Global", "Play / Pause transport across all radials, drawers, and sheets"),
        ("; / g->p", "Global", "Toggle Jam Performance HUD (z..m, chromatic, 1..8 scale degrees)"),
        ("f / ff", "Cluster", "Flash Jump 1-hop / 2-hop outer neighborhood via SafeTag"),
        ("e / W", "Node / Note / Slice", "Sculpt Radial Halo; Shift+W opens Parameter Bind (Macro/Curve/Cord/MIDI Learn)"),
        ("w", "Neighbor / Hub", "Wire Sculptor at Bezier midpoint (Amount/Mode/Curve/Range/Unplug)"),
        ("i / X", "Wire / Node", "Splice Inline onto wire (i); Dissolve node & heal wires (X)"),
        ("a + hjkl", "Cluster", "Attach domain-valid generator, modulator, or processor in sector"),
        ("z", "Cluster", "Group Chord: [z] Fold, [p] Poly(8), [t/k] Kit, [g] Visual, [a] Member, [n] Pin, [u] Unwrap"),
        ("g", "Global", "Go Radial: Sections, [m] Macros, [b] Console, [s] Browser, [d] Devices, [o] File, [,] Settings"),
        ("c / t", "Global", "Cue Section pass (c); Transport [p] Play [v] Vamp [f] Follow [u] Audition [r] Rec [b] BPM [s] Swing"),
        ("y/p · Y/P", "Global Register", "Share Cord yank/plug (y/p); Clone & Attach subgraph blueprint (Y/P)"),
    ];
    let all_items = entries
        .into_iter()
        .map(|(chord, scope, summary)| FilterItem {
            title: format!("{chord}  —  {summary}"),
            subtitle: scope.into(),
            badge: chord.into(),
            root: None,
            payload: FilterItemPayload::HelpEntry {
                chord: chord.into(),
                scope: scope.into(),
                summary: summary.into(),
            },
        })
        .collect();
    SheetSession {
        kind: SheetKind::Help,
        title: "KEYMAP & RADIAL CHORDS (?)".into(),
        tabs: vec!["All Shortcuts".into()],
        active_tab: 0,
        body: SheetBody::FilterList {
            query: String::new(),
            scopes: vec!["All".into()],
            active_scope: 0,
            all_items,
            selected: 0,
        },
        auto_audition: false,
    }
}
