//! Mode badges, contextual bimanual left-hand + mouse hints, and interactive tutorial steps.
use super::*;
use crate::commands::NormalScope;

/// Dynamic view flags that select contextual hint labels within a [`NormalScope`].
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NormalHintFlags {
    pub on_chain: bool,
    pub recording: bool,
    pub visual_take: bool,
    pub take_armed: bool,
}

/// Authoritative left-hand `Phrase Bloom` halo hints when composing on `Pattern · Notes`.
pub(crate) fn phrase_bloom_hints() -> Vec<(&'static str, &'static str)> {
    vec![
        ("W/E/R/T", "step/skip/5th/oct ↑"),
        ("S/D/F/G", "step/skip/5th/oct ↓"),
        ("A / X", "repeat / rest"),
        ("1–4 / .", "1/16..1/2 / dot"),
        ("/2–5", "tuplet"),
        ("Z P/L/R", "chord / triad"),
        ("C / Esc", "close halo"),
    ]
}

/// Authoritative modeless workspace hints for every [`NormalScope`].
pub(crate) fn normal_hints_for_scope(
    scope: NormalScope,
    flags: NormalHintFlags,
) -> Vec<(&'static str, &'static str)> {
    match scope {
        NormalScope::ArrangePlacements => vec![
            ("Drag / Alt+Drag", "move / dup"),
            ("C", "create"),
            ("D / X", "dup / del"),
            ("W / S", "mute / solo"),
            ("R", "edit sec/lane"),
            ("A", "audition"),
            ("F", "fit song"),
            ("V / Q", "lens / pie"),
        ],
        NormalScope::ArrangeEvaluated => vec![
            ("Click / Enter", "provenance"),
            ("W / S", "mute / solo"),
            ("R", "edit sec/lane"),
            ("F", "fit song"),
            ("V / Q", "lens / pie"),
        ],
        NormalScope::PatternNotes => vec![
            ("Click / Drag", "note / move"),
            ("C / Mid-Click", "Phrase Bloom"),
            ("i", "step insert"),
            ("E / 0", "exact / reset"),
            ("D / X", "fork / del"),
            ("A", "audition"),
            ("F", "fit"),
            ("Q", "note pie"),
        ],
        NormalScope::PatternValues => vec![
            ("Drag", "breakpoint"),
            ("E / Enter", "exact"),
            ("0 / X", "del point"),
            ("D / R", "fork / edit"),
            ("F", "fit"),
            ("Q", "pie"),
        ],
        NormalScope::PatternRhythm => vec![
            ("Click / X", "toggle hit"),
            ("D / R", "fork / edit"),
            ("A", "audition"),
            ("F", "fit"),
            ("Q", "pie"),
        ],
        NormalScope::PatternDerived | NormalScope::PatternGenerator => vec![
            ("Click source", "follow"),
            ("W", "bypass"),
            ("D / R", "fork / edit"),
            ("A", "audition"),
            ("F", "fit"),
            ("Q", "pie"),
        ],
        NormalScope::DetailPlacement => vec![
            ("Drag", "knobs / phase"),
            ("V", "Orbit / Roll"),
            if flags.on_chain {
                ("C / W / X", "wrap / byp / unwrap")
            } else {
                ("C", "wrap transform")
            },
            ("E / 0", "exact / reset"),
            ("D / R", "dup / replace"),
            ("A", "audition"),
            ("Q", "pie"),
        ],
        NormalScope::DetailSection => vec![
            ("Drag", "knobs / phase"),
            ("V", "Orbit / Roll"),
            ("D", "repeat section"),
            ("E / 0", "exact / reset"),
            ("R", "edit section"),
            ("A", "cue section"),
            ("Q", "pie"),
        ],
        NormalScope::DetailLane => vec![
            ("Drag", "knobs"),
            if flags.on_chain {
                ("C / W / X", "wrap / byp / unwrap")
            } else {
                ("C", "wrap transform")
            },
            ("W / S", "mute / solo"),
            ("E / 0", "exact / reset"),
            ("R", "rename / inst"),
            ("A", "audition"),
            ("Q", "pie"),
        ],
        NormalScope::DetailChannel => vec![
            ("Drag", "knobs"),
            ("C", "add FX/send/duck"),
            ("W / S", "mute / solo"),
            ("E / 0", "exact / reset"),
            ("R", "rename"),
            ("X", "remove item"),
            ("Q", "bind pie"),
        ],
        NormalScope::DetailFilterEffect | NormalScope::DetailEffect => vec![
            ("Drag", "knobs / 2D plot"),
            ("W", "bypass"),
            ("E / 0", "exact / reset"),
            ("R", "rename"),
            ("Shift+X", "del FX"),
            ("Q / R-Click", "bind pie"),
        ],
        NormalScope::DetailInstrumentPanel => vec![
            ("Drag", "knobs / 2D plot"),
            ("Shift+Drag", "10× fine"),
            ("C / X", "add / del mod"),
            ("E / 0", "exact / reset"),
            ("R", "rename"),
            ("A", "audition"),
            ("V / Q", "tab / bind pie"),
        ],
        NormalScope::DetailInstrumentPatchbay => vec![
            ("Drag port", "patch cable"),
            ("Drag knob", "cable amount"),
            ("C / X", "add mod / cut"),
            ("E / 0", "exact / reset"),
            ("A", "audition"),
            ("V / Q", "tab / pie"),
        ],
        NormalScope::DetailInstrumentZones => vec![
            ("Drag", "knobs / 2D zones"),
            ("C / D / X", "add / dup / del zone"),
            ("E / 0", "exact / reset"),
            ("R", "rename"),
            ("A", "audition"),
            ("V / Q", "tab / bind pie"),
        ],
        NormalScope::Sample => {
            if flags.recording {
                vec![
                    ("T", "transport / rec pie"),
                    ("Space", "stop & save"),
                    ("Cmd/Ctrl+B", "browse samples"),
                ]
            } else {
                vec![
                    ("Drag", "flags / knobs"),
                    ("C / X", "slice / del"),
                    ("E / 0", "exact / reset"),
                    ("R", "rename slice"),
                    ("A", "audition"),
                    ("F", "fit wave"),
                    ("Q", "sample pie"),
                ]
            }
        }
        NormalScope::Mixer => vec![
            ("Drag", "fader / pan / send"),
            ("W / S", "mute / solo"),
            ("C", "add FX/send/duck"),
            ("E / 0", "exact / unity"),
            ("R", "rename"),
            ("X / Shift+X", "del item / ch"),
            ("Q / R-Click", "bind pie"),
        ],
        NormalScope::Macros => vec![
            ("Drag", "macro dial"),
            ("C", "bind param"),
            ("E / 0", "exact / reset"),
            ("R", "rename"),
            ("X / Shift+X", "unbind / clear"),
            ("Q / R-Click", "bind pie"),
        ],
        NormalScope::BankLaunch => vec![
            ("Click / Enter", "launch"),
            ("C", "add slot"),
            ("W / S", "mute / solo"),
            ("R / X", "phase / release"),
            ("A", "audition"),
            ("V / Q", "material / pie"),
        ],
        NormalScope::BankMaterial => vec![
            ("Click / Enter", "open"),
            ("C", "create"),
            ("D / R / X", "fork / edit / del"),
            ("A", "audition"),
            ("/", "filter"),
            ("V / Q", "launch / pie"),
        ],
        NormalScope::Take if flags.visual_take => vec![
            ("Click", "extend range"),
            ("Enter / Alt+C", "keep range"),
            ("Esc", "clear marks"),
        ],
        NormalScope::Take => vec![
            ("Click / Enter", "select / keep"),
            ("Cmd/Ctrl+S", "save take"),
            ("X / Shift+X", "clear / discard"),
            (
                "T",
                if flags.take_armed {
                    "take pie"
                } else {
                    "arm take"
                },
            ),
            ("Q", "pie"),
        ],
        NormalScope::GraphSignal => vec![
            ("Click / Enter", "open node"),
            ("C / X", "add / unlink cable"),
            ("F", "fit"),
            ("V / Q", "comp / pie"),
        ],
        NormalScope::GraphComposition => vec![
            ("Click / Enter", "open node"),
            ("C / W / X", "wrap / byp / unwrap"),
            ("R", "props"),
            ("F", "fit"),
            ("V / Q", "signal / pie"),
        ],
        NormalScope::DevicesAudio => vec![
            ("Click / Enter", "pick / run"),
            ("R", "rescan"),
            ("V", "MIDI tab"),
            ("Cmd/Ctrl+S", "save"),
        ],
        NormalScope::DevicesMidi => vec![
            ("Click / Enter", "pick / learn"),
            ("C / X", "add / del map"),
            ("R", "rescan"),
            ("V", "Audio tab"),
            ("Cmd/Ctrl+S", "save"),
        ],
        NormalScope::Global => vec![
            ("1–5", "decks"),
            ("Tab", "next pane"),
            ("Q / G / T / Z / V", "cursor pies"),
            ("`", "palette"),
            ("?", "help"),
        ],
    }
}

pub(crate) fn settings_overlay_hints(editing_values: bool) -> Vec<(&'static str, &'static str)> {
    if editing_values {
        vec![
            ("←/→", "adjust"),
            ("↑/↓", "row"),
            ("Tab", "group"),
            ("Bksp", "reset"),
            ("Enter", "exact/toggle"),
            ("Cmd/Ctrl+S", "save"),
            ("Esc", "browse"),
        ]
    } else {
        vec![
            ("↑/↓", "row"),
            ("Tab", "group"),
            ("←/→", "adjust"),
            ("Enter", "exact/toggle"),
            ("a / x", "add/del dir"),
            ("F", "Finder"),
            ("Cmd/Ctrl+S", "save"),
            ("r", "defaults"),
            ("Esc", "close"),
        ]
    }
}

pub(crate) fn song_props_overlay_hints(editing_values: bool) -> Vec<(&'static str, &'static str)> {
    if editing_values {
        vec![
            ("←/→", "adjust"),
            ("↑/↓", "row"),
            ("Tab", "group"),
            ("Bksp", "reset"),
            ("Enter", "exact/rename"),
            ("Cmd/Ctrl+Z", "undo"),
            ("Esc", "browse"),
        ]
    } else {
        vec![
            ("↑/↓", "row"),
            ("Tab", "group"),
            ("←/→", "adjust"),
            ("Enter", "exact/rename"),
            ("Cmd/Ctrl+Z", "undo"),
            ("Esc", "close"),
        ]
    }
}

pub(crate) fn help_overlay_hints(has_query: bool) -> Vec<(&'static str, &'static str)> {
    vec![
        ("←/→ Tab", "tab"),
        ("↑/↓", "scroll"),
        ("/", "search"),
        ("Esc", if has_query { "clear filter" } else { "close" }),
    ]
}

pub(crate) fn confirm_overlay_hints(
    quit_dirty: bool,
    is_untitled: bool,
) -> Vec<(&'static str, &'static str)> {
    if quit_dirty {
        vec![
            (
                "s",
                if is_untitled {
                    "save as"
                } else {
                    "save & quit"
                },
            ),
            ("y / Enter", "discard & quit"),
            ("Esc", "cancel"),
        ]
    } else {
        vec![("y / Enter", "confirm"), ("Esc", "cancel")]
    }
}

pub(crate) fn inspect_overlay_hints(assets: bool) -> Vec<(&'static str, &'static str)> {
    if assets {
        vec![("↑/↓", "scroll"), ("r", "reload samples"), ("Esc", "back")]
    } else {
        vec![("↑/↓", "scroll"), ("Esc", "back")]
    }
}

pub(crate) fn tutorial_overlay_hints() -> Vec<(&'static str, &'static str)> {
    vec![("↑/↓", "lesson"), ("Enter", "try action"), ("Esc", "back")]
}

pub(crate) fn file_hub_export_hints(editing_export: bool) -> Vec<(&'static str, &'static str)> {
    if editing_export {
        vec![
            ("←/→", "cycle"),
            ("↑/↓", "row"),
            ("Enter", "render"),
            ("Esc", "browse"),
        ]
    } else {
        vec![("←/→", "adjust"), ("Enter", "cycle/render")]
    }
}

pub(crate) fn file_hub_save_hints() -> Vec<(&'static str, &'static str)> {
    vec![("Enter", "run"), ("e", "edit path")]
}

pub const TUTORIAL: &[(&str, &str, &str)] = &[
    (
        "1 · Material before sound",
        "Press 2 to open the Pattern deck and sculpt notes, rhythms, and value curves directly with the mouse or Phrase Bloom (C).",
        "Open Pattern Deck",
    ),
    (
        "2 · Author reusable nodes",
        "Press C (or Cmd/Ctrl+N, or ` for the Action Palette) to create Notes, Rhythm, Values, or Euclidean material nodes.",
        "New Node",
    ),
    (
        "3 · Retain the relationship",
        "Open the Action Palette (`) or Q target pie to derive or wrap a node (follow harmony, mask rhythm, swing, arp, transpose, velocity, control).",
        "Derive Node",
    ),
    (
        "4 · Give a sound a destination",
        "Press 3 to open the Rack Instrument deck or create a unified Rack instrument (Synth, Sampler, Kit, or Modular) with its own Audio channel.",
        "New Instrument",
    ),
    (
        "5 · Bind a lane to an instrument",
        "Create an arrangement Lane with its instrument, voice knobs, placements, and launch slots.",
        "New Lane",
    ),
    (
        "6 · Schedule material on the timeline",
        "Place a Node onto a Lane and inspect its polyrhythmic phase ring in the Conductor Orbit stage.",
        "Place Node on Arrangement",
    ),
    (
        "7 · Create a placed lane in one step",
        "Create a Node, Instrument, Lane, and Arrangement placement together in one workflow.",
        "New Placed Lane",
    ),
    (
        "8 · Listen and inspect",
        "Space plays the song (Shift+Space plays from hovered bar). Inspect Node Dependencies reveals upstream sources and consumers.",
        "Inspect Node Dependencies",
    ),
    (
        "9 · Shape song properties",
        "Press Cmd/Ctrl+I (or G pie → Song Props) to adjust Title, BPM, Key, Scale, Length, End Rule, and Live Timing on the undo stack.",
        "Song Properties",
    ),
    (
        "10 · Save the relationships",
        "The project stores nodes, transforms, lanes, and placements—not expanded phrase banks. Press Cmd/Ctrl+S or open File Hub (Cmd/Ctrl+F).",
        "Save Project / Save As / Bundle",
    ),
];

impl App {
    pub fn mode_name(&self) -> &'static str {
        use crate::state::{ActiveOverlay, WorkspaceMode};
        match self.overlays.top() {
            Some(ActiveOverlay::Confirm(_)) => "CONFIRM",
            Some(ActiveOverlay::ValueInput(_)) => "VALUE ENTRY",
            Some(ActiveOverlay::Radial(r)) => r.mode_name(),
            Some(ActiveOverlay::Picker(_)) => "PICK",
            Some(ActiveOverlay::Authoring { .. }) => "AUTHORING",
            Some(ActiveOverlay::Create { .. }) => "NEW",
            Some(ActiveOverlay::Workflow { .. }) => "WORKFLOW",
            Some(ActiveOverlay::Browser(_)) => "SAMPLES",
            Some(ActiveOverlay::PresetBrowser(_)) => "PRESETS",
            Some(ActiveOverlay::GrooveBrowser(_)) => "FILTER GROOVES",
            Some(ActiveOverlay::SongProperties(sp)) if sp.editing_values => "SONG PROPS · EDIT",
            Some(ActiveOverlay::SongProperties(_)) => "SONG PROPS",
            Some(ActiveOverlay::Palette(_)) => "PALETTE",
            Some(ActiveOverlay::Search { .. }) => "SEARCH",
            Some(ActiveOverlay::Help) => "HELP",
            Some(ActiveOverlay::Settings) if self.settings_ui.editing_values => "SETTINGS · EDIT",
            Some(ActiveOverlay::Settings) => "SETTINGS",
            Some(ActiveOverlay::FileHub(h)) if h.editing_export => "FILES · EDIT",
            Some(ActiveOverlay::FileHub(_)) => "FILES",
            Some(ActiveOverlay::Inspect) => "INSPECT",
            Some(ActiveOverlay::Assets) => "ASSETS",
            Some(ActiveOverlay::Tutorial) => "TUTORIAL",
            Some(ActiveOverlay::ArrangementInspect) => "EVENT PROVENANCE",
            None => match self.input.workspace_mode {
                WorkspaceMode::Normal if self.is_compose_halo_active() => "COMPOSE",
                WorkspaceMode::Normal => "STUDIO",
                WorkspaceMode::Insert => "STEP INSERT",
                WorkspaceMode::Jam => "JAM",
            },
        }
    }

    pub fn mode_badge_tone(&self) -> crate::view::ChromeModeBadgeTone {
        use crate::radial::RadialLeader;
        use crate::state::{ActiveOverlay, WorkspaceMode};
        use crate::view::{ChromeModeBadgeTone, UiModeKind};

        match self.ui_mode_kind() {
            UiModeKind::Jam => ChromeModeBadgeTone::Jam,
            UiModeKind::Compose => ChromeModeBadgeTone::Edit,
            UiModeKind::Normal | UiModeKind::Overlay => match self.overlays.top() {
                Some(ActiveOverlay::ValueInput(_)) => ChromeModeBadgeTone::ValueEntry,
                Some(ActiveOverlay::Radial(r)) if r.leader() == Some(RadialLeader::Stage) => {
                    ChromeModeBadgeTone::Stage
                }
                Some(
                    ActiveOverlay::Palette(_)
                    | ActiveOverlay::PresetBrowser(_)
                    | ActiveOverlay::SongProperties(_)
                    | ActiveOverlay::Search { .. },
                ) => ChromeModeBadgeTone::CommandModal,
                None if self.input.workspace_mode == WorkspaceMode::Insert => {
                    ChromeModeBadgeTone::StepInsert
                }
                _ => ChromeModeBadgeTone::Focus,
            },
        }
    }

    pub fn hints(&self) -> Vec<(String, String)> {
        use crate::radial::RadialLeader;
        use crate::state::{ActiveOverlay, WorkspaceMode};

        if matches!(self.overlays.top(), Some(ActiveOverlay::Picker(_))) && !self.picker_searching()
        {
            let choose = crate::picker::quick_digit_choose_hint(self.picker_visible_count());
            let esc = if !self.picker_query().is_empty() {
                "clear filter"
            } else {
                "back"
            };
            let mut items = vec![
                (choose, "choose".into()),
                ("↑/↓".into(), "move".into()),
                ("/".into(), "filter".into()),
            ];
            if self.picker_supports_audition() {
                items.push(("A".into(), "audition".into()));
            }
            items.push(("Esc".into(), esc.into()));
            return items;
        }

        let pairs: Vec<(&'static str, &'static str)> = match self.overlays.top() {
            Some(ActiveOverlay::Confirm(ConfirmAction::Quit)) if self.dirty() => {
                confirm_overlay_hints(true, self.doc.is_untitled())
            }
            Some(ActiveOverlay::Confirm(_)) => confirm_overlay_hints(false, false),
            Some(ActiveOverlay::ValueInput(_)) => vec![
                ("Enter", "commit value"),
                ("Esc", "cancel"),
                ("Ctrl+u", "clear"),
            ],
            Some(ActiveOverlay::Radial(r)) => match r.leader().filter(|_| r.stack.len() == 1) {
                Some(RadialLeader::Stage) => vec![
                    ("Enter / f", "fire on boundary"),
                    ("x", "discard"),
                    ("Esc", "keep staging"),
                ],
                Some(RadialLeader::Interpolation) => vec![
                    ("w", "Hold"),
                    ("e", "Ramp"),
                    ("s", "node default"),
                    ("Esc", "cancel"),
                ],
                Some(_) => vec![
                    ("flick / [tag]", "choose"),
                    ("↑/↓ Tab", "move"),
                    ("Esc", "close"),
                ],
                None => vec![
                    ("flick / [tag]", "choose"),
                    ("Drag", "sculpt"),
                    ("0 / =", "reset / exact"),
                    ("Bksp", "up"),
                    ("Esc", "close"),
                ],
            },
            Some(ActiveOverlay::Create { .. }) => vec![
                ("p", "placed lane"),
                ("n/r/d/v/s/g/e/a", "node/derive"),
                ("i/l/o/t", "song objects"),
                ("c/f/w/u/y", "ch/fx/send/duck/mod"),
                ("↑/↓", "select"),
                ("Esc", "cancel"),
            ],
            Some(ActiveOverlay::Browser(b)) => {
                if b.searching {
                    vec![
                        ("type", "filter"),
                        ("↑/↓", "select"),
                        ("Enter", "apply filter"),
                        ("Ctrl+u", "clear"),
                        ("Esc", "clear search"),
                    ]
                } else {
                    vec![
                        ("↑/↓", "select"),
                        ("/", "filter"),
                        ("A", "audition"),
                        ("Enter", "choose"),
                        ("r / R", "reload/rescan"),
                        (
                            "Esc",
                            if !self.assets.library.query.is_empty() {
                                "clear filter"
                            } else {
                                "back"
                            },
                        ),
                    ]
                }
            }
            Some(ActiveOverlay::Workflow { .. } | ActiveOverlay::Authoring { .. }) => vec![
                ("Enter", "accept field"),
                ("Cmd/Ctrl+Enter", "commit"),
                ("↑/↓", "choose"),
                ("/", "filter"),
                ("Shift+Tab", "back"),
                ("Esc", "cancel"),
            ],
            Some(ActiveOverlay::PresetBrowser(p)) => {
                if p.list.searching {
                    vec![
                        ("type", "filter presets"),
                        ("↑/↓", "preview"),
                        ("Enter", "apply filter"),
                        ("Ctrl+u", "clear"),
                        ("Esc", "cancel filter"),
                    ]
                } else {
                    vec![
                        ("←/→", "category"),
                        ("↑/↓", "live preview"),
                        ("s", "save preset"),
                        ("R", "reload"),
                        ("A", "audition"),
                        ("/", "filter"),
                        ("Space", "play/pause"),
                        ("Enter", "load preset"),
                        (
                            "Esc",
                            if !p.list.query.is_empty() {
                                "clear filter"
                            } else {
                                "restore"
                            },
                        ),
                    ]
                }
            }
            Some(ActiveOverlay::GrooveBrowser(g)) => {
                if g.list.searching {
                    vec![
                        ("type", "filter grooves"),
                        ("↑/↓", "preview"),
                        ("Enter", "apply filter"),
                        ("Ctrl+u", "clear"),
                        ("Esc", "cancel filter"),
                    ]
                } else {
                    vec![
                        ("↑/↓", "live preview"),
                        ("/", "filter"),
                        ("f", "fork pattern"),
                        ("s", "save groove"),
                        ("o", "load bank"),
                        ("Space", "play/pause"),
                        ("Enter", "load groove"),
                        (
                            "Esc",
                            if !g.list.query.is_empty() {
                                "clear filter"
                            } else {
                                "restore"
                            },
                        ),
                    ]
                }
            }
            Some(ActiveOverlay::SongProperties(sp)) if sp.title_buf.is_some() => vec![
                ("type", "song title"),
                ("Enter", "rename"),
                ("Ctrl+u", "clear"),
                ("Esc", "cancel"),
            ],
            Some(ActiveOverlay::SongProperties(sp)) => song_props_overlay_hints(sp.editing_values),
            Some(ActiveOverlay::Palette(_)) => vec![
                ("type", "fuzzy search"),
                ("↑/↓ Tab", "select"),
                ("Enter", "run"),
                ("Ctrl+u", "clear"),
                ("Esc", "close"),
            ],
            Some(ActiveOverlay::Search { .. }) => vec![
                ("type", "filter"),
                ("↑/↓", "select"),
                ("Enter", "keep"),
                ("Esc", "clear"),
            ],
            Some(ActiveOverlay::ArrangementInspect) => vec![
                ("↑/↓", "source row"),
                ("s / Enter", "follow source"),
                ("o", "local occurrence"),
                ("i", "instrument"),
                ("Esc", "back"),
            ],
            Some(ActiveOverlay::Help) if self.help_ui.searching => vec![
                ("type", "filter help"),
                ("↑/↓", "scroll"),
                ("Enter", "apply filter"),
                ("Ctrl+u", "clear"),
                ("Esc", "clear search"),
            ],
            Some(ActiveOverlay::Help) => help_overlay_hints(!self.help_ui.query.is_empty()),
            Some(ActiveOverlay::Settings) if self.settings_ui.editing.is_some() => vec![
                ("type", "folder path"),
                ("Enter", "add dir"),
                ("Ctrl+u", "clear"),
                ("Esc", "cancel"),
            ],
            Some(ActiveOverlay::Settings) => {
                settings_overlay_hints(self.settings_ui.editing_values)
            }
            Some(ActiveOverlay::FileHub(h)) if h.searching => vec![
                ("type", "filter"),
                ("↑/↓", "select"),
                ("Enter", "apply filter"),
                ("Ctrl+u", "clear"),
                ("Esc", "clear search"),
            ],
            Some(ActiveOverlay::FileHub(h)) if h.editing_field.is_some() => vec![
                ("type", "path"),
                ("Enter", "apply path"),
                ("Ctrl+u", "clear"),
                ("Esc", "cancel"),
            ],
            Some(ActiveOverlay::FileHub(h)) if h.editing_export => file_hub_export_hints(true),
            Some(ActiveOverlay::FileHub(h)) => {
                use crate::file_hub::FileHubTab;
                let (tab, has_query) = (h.tab, !h.query.is_empty());
                let mut items = vec![("←/→ 1–5", "tab"), ("↑/↓", "select")];
                match tab {
                    FileHubTab::Quick => {
                        items.extend([("Enter", "open"), ("/", "search all")]);
                    }
                    FileHubTab::Browse => {
                        items.extend([
                            ("Enter", "open/dir"),
                            ("Bksp", "up"),
                            ("~ / .", "home/proj"),
                            ("/", "filter"),
                        ]);
                    }
                    FileHubTab::Import => {
                        items.extend([
                            ("Enter", "import/dir"),
                            ("Bksp", "up"),
                            ("~ / .", "home/proj"),
                            ("/", "filter"),
                            ("R", "reload"),
                        ]);
                    }
                    FileHubTab::Save => {
                        items.extend(file_hub_save_hints());
                    }
                    FileHubTab::Export => {
                        items.extend(file_hub_export_hints(false));
                    }
                }
                items.extend([
                    ("F", "Finder"),
                    ("Space", "play/pause"),
                    ("Esc", if has_query { "clear filter" } else { "close" }),
                ]);
                items
            }
            Some(ActiveOverlay::Inspect) => inspect_overlay_hints(false),
            Some(ActiveOverlay::Assets) => inspect_overlay_hints(true),
            Some(ActiveOverlay::Tutorial) => tutorial_overlay_hints(),
            Some(ActiveOverlay::Picker(_)) => vec![
                ("type", "filter"),
                ("↑/↓", "select"),
                ("Enter", "apply filter"),
                ("Ctrl+u", "clear"),
                ("Esc", "clear search"),
            ],
            None => match self.input.workspace_mode {
                WorkspaceMode::Jam if self.input.lane_layer.is_some() => vec![
                    ("1–9", "launch live override"),
                    ("lane key", "toggle override"),
                    ("Alt+x/c", "release/keep"),
                    ("other keys", "close layer"),
                    ("Esc", "back"),
                ],
                WorkspaceMode::Jam if self.staging.is_some() => {
                    let mut hints = vec![("1–0", "section"), ("q–p", "stage lane")];
                    if self.jam_bank_count() > 1 {
                        hints.push(("Tab", "bank"));
                    }
                    hints.extend([
                        ("Enter", "fire staged"),
                        ("Space", "play"),
                        ("Esc", "leave"),
                    ]);
                    hints
                }
                WorkspaceMode::Jam => {
                    let mut hints = vec![("1–0", "section"), ("q–p", "lane")];
                    if self.jam_bank_count() > 1 {
                        hints.push(("Tab", "bank"));
                    }
                    hints.extend([
                        ("z–,", "notes"),
                        ("Shift", "accent"),
                        ("</>", "octave"),
                        ("Alt+m/s/x/c", "mute/solo/rel/keep"),
                        ("Bksp", "cancel queued"),
                        ("Esc", "leave"),
                    ]);
                    hints
                }
                WorkspaceMode::Insert => vec![
                    ("1–8", "degree"),
                    ("z–,", "piano notes"),
                    ("Shift", "accent"),
                    ("</>", "octave"),
                    (".", "rest"),
                    ("Esc", "studio"),
                ],
                WorkspaceMode::Normal if self.is_compose_halo_active() => phrase_bloom_hints(),
                WorkspaceMode::Normal if self.staging.is_some() => vec![
                    ("Alt+Enter", "fire"),
                    ("Cmd/Ctrl+Z", "pop"),
                    ("Esc", "discard"),
                    ("Alt+m/s/x", "stage lane"),
                    ("Alt+1–0", "stage section"),
                ],
                WorkspaceMode::Normal => {
                    let flags = NormalHintFlags {
                        on_chain: matches!(
                            self.selected_control().map(|c| c.target),
                            Some(ControlTarget::Chain { .. })
                        ),
                        recording: self.recording.is_active(),
                        visual_take: self.takes.visual_anchor.is_some(),
                        take_armed: self.takes.armed,
                    };
                    normal_hints_for_scope(self.normal_scope(), flags)
                }
            },
        };
        pairs
            .into_iter()
            .map(|(a, b)| (a.into(), b.into()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::{Lane, Project, Section};
    use cadence_core::runtime::AudioSnapshot;

    #[test]
    fn jam_hints_and_hud_surface_tab_bank_only_when_exceeding_ten_lanes_or_sections() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.json");
        let snap = AudioSnapshot::default();

        let mut app = App::new_in_memory(Project::demo(), path.clone()).unwrap();
        assert!(app.project().lanes.len() <= LANE_KEYS.len());
        assert!(app.project().sections.len() <= SECTION_KEYS.len());
        app.press_keys(["Ctrl+j"]).unwrap();
        assert!(
            !app.hints().iter().any(|(k, d)| k == "Tab" && d == "bank"),
            "Jam hints must omit Tab bank when lanes and sections fit in one bank"
        );
        app.staging = Some(Vec::new());
        assert!(
            !app.hints().iter().any(|(k, d)| k == "Tab" && d == "bank"),
            "Staged Jam hints must omit Tab bank when lanes and sections fit in one bank"
        );
        app.staging = None;
        let hud = app.frame_view(&snap, "ok").jam_hud.expect("jam_hud");
        assert_eq!(hud.bank, 0);
        assert_eq!(hud.bank_count, 1);

        let mut project_lanes = Project::demo();
        let mut next_id = project_lanes.max_id() + 1;
        let inst_id = project_lanes.instruments[0].id;
        while project_lanes.lanes.len() < 11 {
            let n = project_lanes.lanes.len() + 1;
            project_lanes
                .lanes
                .push(Lane::new(next_id, format!("Extra Lane {n}"), inst_id));
            next_id += 1;
        }
        let mut app_lanes = App::new_in_memory(project_lanes, path.clone()).unwrap();
        app_lanes.press_keys(["Ctrl+j"]).unwrap();
        assert!(
            app_lanes
                .hints()
                .iter()
                .any(|(k, d)| k == "Tab" && d == "bank"),
            "Jam hints must surface Tab bank when lanes exceed 10"
        );
        app_lanes.staging = Some(Vec::new());
        assert!(
            app_lanes
                .hints()
                .iter()
                .any(|(k, d)| k == "Tab" && d == "bank"),
            "Staged Jam hints must surface Tab bank when lanes exceed 10"
        );
        app_lanes.staging = None;
        let hud1 = app_lanes.frame_view(&snap, "ok").jam_hud.expect("jam_hud");
        assert_eq!(hud1.bank, 0);
        assert_eq!(hud1.bank_count, 2);
        app_lanes
            .handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE))
            .unwrap();
        let hud2 = app_lanes.frame_view(&snap, "ok").jam_hud.expect("jam_hud");
        assert_eq!(hud2.bank, 1);
        assert_eq!(hud2.bank_count, 2);
        assert_eq!(hud2.lanes.len(), 1);
        assert_eq!(hud2.lanes[0].0, 'q');
        assert_eq!(hud2.lanes[0].1, "Extra Lane 11");

        let mut project_secs = Project::demo();
        let mut next_id = project_secs.max_id() + 1;
        let song_end = project_secs.arrangement_steps() as u32;
        while project_secs.sections.len() < 11 {
            let n = project_secs.sections.len() + 1;
            project_secs
                .sections
                .push(Section::new(next_id, format!("Sec {n}"), 16));
            project_secs.instances.push(SectionInstance::new(
                next_id + 1,
                next_id,
                song_end + (n as u32 - 3) * 16,
            ));
            project_secs.bars += 1;
            next_id += 2;
        }
        let mut app_secs = App::new_in_memory(project_secs, path).unwrap();
        app_secs.press_keys(["Ctrl+j"]).unwrap();
        assert!(
            app_secs
                .hints()
                .iter()
                .any(|(k, d)| k == "Tab" && d == "bank"),
            "Jam hints must surface Tab bank when sections exceed 10"
        );
        app_secs
            .handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE))
            .unwrap();
        let hud_sec2 = app_secs.frame_view(&snap, "ok").jam_hud.expect("jam_hud");
        assert_eq!(hud_sec2.bank, 1);
        assert_eq!(hud_sec2.bank_count, 2);
        assert_eq!(hud_sec2.sections.len(), 1);
        assert_eq!(hud_sec2.sections[0].0, '1');
        assert_eq!(hud_sec2.sections[0].1, "Sec 11");
    }

    #[test]
    fn pick_mode_audition_hint_is_gated_by_picker_purpose() {
        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("/tmp/pick-hint.json")).unwrap();
        let lane_id = app.project().lanes[0].id;
        let pl_id = app.project().lanes[0].placements[0].id;

        app.open_placement_context_picker(pl_id).unwrap();
        assert_eq!(app.mode_name(), "PICK");
        assert!(
            !app.hints().iter().any(|(k, d)| k == "A" && d == "audition"),
            "Placement context picker must not advertise audition"
        );
        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        app.open_replace_lane_instrument(lane_id).unwrap();
        assert_eq!(app.mode_name(), "PICK");
        assert!(
            app.hints().iter().any(|(k, d)| k == "A" && d == "audition"),
            "Instrument picker must advertise audition"
        );
    }

    #[test]
    fn workspace_and_modal_hints_contain_zero_legacy_vim_navigation_or_edit_mode_tokens() {
        for &scope in NormalScope::ALL {
            for (keys, desc) in normal_hints_for_scope(scope, NormalHintFlags::default()) {
                assert!(
                    !keys.contains("hjkl")
                        && !keys.contains("j/k")
                        && !keys.contains("h/l")
                        && !keys.contains(';'),
                    "Scope {scope:?} hint ({keys:?}, {desc:?}) contains retired navigation token"
                );
                assert_ne!(
                    desc, "edit",
                    "Scope {scope:?} hint ({keys:?}, {desc:?}) advertises retired modal edit toggle"
                );
            }
        }
    }
}
