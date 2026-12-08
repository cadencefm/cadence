//! Mode names, contextual key hints and the tutorial.
use super::*;
use crate::commands::NormalScope;

/// Dynamic view flags that select sub-variant labels within a [`NormalScope`]'s hint bar.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NormalHintFlags {
    pub on_chain: bool,
    pub recording: bool,
    pub visual_take: bool,
    pub take_armed: bool,
    pub pattern_nudgable: bool,
}

/// Authoritative `Mode::Edit` key hints for each [`NormalScope`].
pub(crate) fn edit_hints_for_scope(scope: NormalScope) -> Vec<(&'static str, &'static str)> {
    match scope {
        NormalScope::ArrangePlacements => vec![
            ("h/l H/L", "move"),
            ("j/k", "lane"),
            (",/. </>", "resize"),
            ("s", "silence"),
            ("o/c/D", "own/cap/detach"),
            ("w", "wrap"),
            ("d/x", "dup/del"),
            ("Enter", "open"),
            ("u/U", "undo/redo"),
            ("Esc", "normal"),
        ],
        NormalScope::PatternNotes => vec![
            ("uiopymnbr", "compose"),
            ("1–4/.", "dur/dot"),
            ("/2–5", "tuplet"),
            ("=", "tie"),
            ("c P/L/R", "chord/triad"),
            ("j/k J/K", "pitch/oct"),
            ("h/l", "gate"),
            (";", "note menu"),
            ("Esc", "normal"),
        ],
        NormalScope::PatternValues => vec![
            ("j/k J/K", "value"),
            ("h/l H/L", "slide"),
            ("m", "Hold/Ramp"),
            ("x", "del point"),
            ("w/b {/}", "point/bar"),
            ("Enter", "exact"),
            ("Esc", "normal"),
        ],
        NormalScope::PatternRhythm => vec![
            ("h/l", "step"),
            ("j/k/Enter", "toggle hit"),
            ("w/b {/}", "hit/bar"),
            ("Esc", "normal"),
        ],
        NormalScope::PatternDerived | NormalScope::PatternGenerator => vec![
            ("h/l H/L", "parameter"),
            ("w/b {/}", "event/bar"),
            ("r", "edit"),
            ("u/U", "undo/redo"),
            ("Esc", "normal"),
        ],
        NormalScope::GraphComposition => vec![
            ("h/l H/L", "parameter"),
            ("j/k", "node"),
            ("d/x/r", "add/rem/edit"),
            ("u/U", "undo/redo"),
            ("Esc", "normal"),
        ],
        NormalScope::DetailInstrumentPatchbay => vec![
            ("h/l H/L", "cable amt"),
            ("j/k w/b", "cable"),
            ("c/x/p", "patch/cut/pin"),
            ("Enter", "exact"),
            ("Bksp", "reset"),
            ("Esc", "normal"),
        ],
        NormalScope::BankLaunch => vec![
            ("j/k", "reorder lane"),
            ("u/U", "undo/redo"),
            ("Esc", "normal"),
        ],
        NormalScope::Sample => vec![
            ("h/l H/L", "adjust"),
            ("j/k", "ctrl"),
            ("[/] {/}", "crop/loop"),
            ("m/v/s/d/D", "mode/snap/slice"),
            ("x/X", "del/clr"),
            ("Bksp", "reset"),
            ("Esc", "normal"),
        ],
        NormalScope::Mixer => vec![
            ("h/l", "strip"),
            ("k/j K/J", "fader/val"),
            ("[/]", "chip"),
            ("{/}", "reorder fx"),
            ("m/s/b", "mute/solo/byp"),
            ("0/Bksp", "unity"),
            ("=/Enter", "exact"),
            ("Esc", "normal"),
        ],
        NormalScope::Macros => vec![
            ("h/l 1–8", "macro"),
            ("k/j K/J", "dial"),
            ("[/]", "binding"),
            ("v", "invert"),
            ("0/Bksp", "reset"),
            ("=/Enter", "exact"),
            ("Esc", "normal"),
        ],
        NormalScope::DetailLane | NormalScope::DetailPlacement => vec![
            ("h/l H/L", "adjust"),
            ("j/k", "row"),
            ("J/K", "reorder chain"),
            ("w/b", "group/byp"),
            ("Enter", "open/exact"),
            ("Bksp", "reset"),
            ("u/U", "undo/redo"),
            ("Esc", "normal"),
        ],
        NormalScope::DetailChannel => vec![
            ("h/l H/L", "adjust"),
            ("j/k", "row"),
            ("J/K", "reorder fx"),
            ("m/s/b", "mute/solo/byp"),
            ("w", "group"),
            ("Enter", "exact"),
            ("Bksp", "reset"),
            ("u/U", "undo/redo"),
            ("Esc", "normal"),
        ],
        NormalScope::DetailEffect | NormalScope::DetailFilterEffect => vec![
            ("h/l", "param pill"),
            ("k/j K/J", "adjust"),
            ("{/}", "reorder fx"),
            ("m", "bypass"),
            ("0/Bksp", "reset"),
            ("=/Enter", "exact"),
            ("u/U", "undo/redo"),
            ("Esc", "normal"),
        ],
        NormalScope::DevicesAudio | NormalScope::DevicesMidi => vec![
            ("h/l H/L", "cycle"),
            ("j/k", "row"),
            ("w/b", "group"),
            ("Enter", "pick/run"),
            ("Bksp", "reset"),
            ("u/U", "undo/redo"),
            ("Esc", "normal"),
        ],
        NormalScope::DetailInstrumentPanel => vec![
            ("h/l", "param pill"),
            ("k/j K/J", "adjust"),
            ("[/]", "module"),
            ("{/}", "reorder pin"),
            ("0/Bksp", "reset"),
            ("=/Enter", "exact"),
            ("u/U", "undo/redo"),
            ("Esc", "normal"),
        ],
        NormalScope::DetailInstrumentZones => vec![
            ("h/l H/L", "adjust"),
            ("j/k", "row"),
            ("J/K", "reorder"),
            ("w/b", "group"),
            ("Enter", "exact"),
            ("Bksp", "reset"),
            ("u/U", "undo/redo"),
            ("Esc", "normal"),
        ],
        _ => vec![
            ("h/l H/L", "adjust"),
            ("j/k", "row"),
            ("w/b", "group"),
            ("Enter", "exact"),
            ("Bksp", "reset"),
            ("u/U", "undo/redo"),
            ("Esc", "normal"),
        ],
    }
}

/// Authoritative `Mode::Normal` key hints for every [`NormalScope`].
pub(crate) fn normal_hints_for_scope(
    scope: NormalScope,
    flags: NormalHintFlags,
) -> Vec<(&'static str, &'static str)> {
    match scope {
        NormalScope::DetailPlacement => vec![
            ("j/k", "field"),
            ("e", "edit"),
            ("Enter", "open/exact"),
            ("r", "replace"),
            if flags.on_chain {
                ("d/x/b", "wrap/unwrap/byp")
            } else {
                ("d", "wrap")
            },
            ("f/v/o", "fork/vary/local"),
            ("X", "clear exc"),
            ("A", "audition"),
            ("Esc", "back"),
        ],
        NormalScope::DetailLane => vec![
            ("j/k", "field"),
            ("e", "edit"),
            ("Enter", "open/exact"),
            if flags.on_chain {
                ("d/x/b", "wrap/unwrap/byp")
            } else {
                ("d", "wrap")
            },
            ("&", "links"),
            if flags.on_chain {
                ("r", "edit")
            } else {
                ("r", "rebind/rename")
            },
            ("X", "delete lane"),
            ("A", "audition"),
            ("Esc", "back"),
        ],
        NormalScope::DetailChannel => vec![
            ("j/k", "row"),
            ("w/b", "group/byp"),
            ("e", "edit"),
            ("Enter", "open/exact"),
            ("a/f/d", "add/fx/duck"),
            ("&/r/v", "links/ren/move"),
            ("C", "clear clip"),
            ("m/s", "mute/solo"),
        ],
        NormalScope::DetailFilterEffect => vec![
            ("j/k", "param"),
            ("w/b", "group"),
            ("e", "edit"),
            ("Enter", "exact/pick"),
            ("P/f", "grooves/fork"),
            ("&", "links"),
            ("r/v", "rename/move"),
            ("m/X", "bypass/del"),
            ("Esc", "back"),
        ],
        NormalScope::DetailEffect => vec![
            ("j/k", "param"),
            ("w/b", "group"),
            ("e", "edit"),
            ("Enter", "exact"),
            ("&", "links"),
            ("r/v", "rename/move"),
            ("m/X", "bypass/del"),
            ("M", "MIDI learn"),
            ("Esc", "back"),
        ],
        NormalScope::Sample => {
            if flags.recording {
                vec![
                    ("ta", "stop/disarm rec"),
                    ("Space", "stop & save"),
                    ("ti", "monitor"),
                    ("tA", "rec dialog"),
                    ("B", "browse"),
                ]
            } else {
                vec![
                    ("h/l H/L", "scrub"),
                    ("w/b", "slice"),
                    ("=/-", "zoom"),
                    ("e", "edit"),
                    ("x/X", "del/clr"),
                    ("E", "edit WAV"),
                    ("T/N", "trim/norm"),
                    ("ta", "rec"),
                    ("A", "play"),
                    ("K", "kit"),
                    ("W", "write RIFF"),
                    ("B", "browse"),
                ]
            }
        }
        NormalScope::DetailInstrumentPanel => vec![
            ("H/L", "tab"),
            ("h/l", "module"),
            ("j/k", "param"),
            ("e", "edit"),
            ("Enter", "exact"),
            ("a/x", "add/del mod"),
            ("p/&/r", "pin/links/ren"),
            ("o/X", "route/del inst"),
            ("P", "presets"),
            ("B", "sample"),
            ("W", "wave"),
            ("A", "audition"),
        ],
        NormalScope::DetailInstrumentPatchbay => vec![
            ("H/L", "tab"),
            ("hjkl", "node"),
            ("w/b", "cable"),
            ("e", "edit"),
            ("c/C/x", "patch/amt/cut"),
            ("Enter", "panel/exact"),
            ("a/&/r", "add/links/ren"),
            ("p/o/X", "pin/route/del"),
            ("A", "audition"),
        ],
        NormalScope::DetailInstrumentZones => vec![
            ("H/L", "tab"),
            ("h/l", "zone"),
            ("j/k", "ctrl"),
            ("e", "edit"),
            ("a/d/x", "add/dup/del"),
            ("&/r/o/X", "links/ren/rt/del"),
            ("Enter", "exact/browse"),
            ("A", "audition"),
        ],
        NormalScope::PatternValues => vec![
            ("h/l", "step"),
            ("{/}", "bar"),
            ("w/b", "point"),
            ("e", "edit"),
            ("Enter", "exact"),
            ("&", "consumers"),
            ("x", "del point"),
            ("y/p", "yank/paste"),
        ],
        NormalScope::PatternRhythm => vec![
            ("h/l", "step"),
            ("{/}", "bar"),
            ("w/b", "hit"),
            ("e", "edit"),
            ("Enter/x", "toggle hit"),
            ("r/d/f/I/X", "edit/der/fork/insp/del"),
            ("y/p", "yank/paste"),
            ("A", "audition"),
        ],
        NormalScope::PatternDerived => {
            let mut hints = vec![
                ("h/l", "step"),
                ("{/}", "bar"),
                ("w/b", "event"),
                ("H/L", "source"),
                ("Enter/gs", "open source"),
            ];
            if flags.pattern_nudgable {
                hints.push(("e", "edit"));
            }
            hints.extend([
                ("r/d", "edit/derive"),
                ("F/f/I/X", "frz/fork/insp/del"),
                ("=/-", "zoom"),
                ("y", "yank"),
                ("A", "audition"),
            ]);
            hints
        }
        NormalScope::PatternGenerator => {
            let mut hints = vec![("h/l", "step"), ("{/}", "bar"), ("w/b", "event")];
            if flags.pattern_nudgable {
                hints.push(("e", "edit"));
            }
            hints.extend([
                ("r/d", "edit/derive"),
                ("F/f/I/X", "frz/fork/insp/del"),
                ("=/-", "zoom"),
                ("y", "yank"),
                ("A", "audition"),
            ]);
            hints
        }
        NormalScope::PatternNotes => vec![
            ("h/l", "step"),
            ("{/}", "bar"),
            ("j/k", "voice"),
            ("w/b", "note"),
            ("e/i", "edit/insert"),
            ("x/X", "del"),
            ("r/f/F/I", "edit/fork/frz/insp"),
            ("y/p", "yank/paste"),
            ("A", "audition"),
        ],
        NormalScope::Take if flags.visual_take => vec![
            ("h/l", "extend range"),
            ("v", "lock range"),
            ("Enter/Alt+c", "keep range"),
            ("Esc", "clear marks"),
        ],
        NormalScope::Take => vec![
            ("h/l", "bar"),
            ("v", "visual mark"),
            ("Enter/Alt+c", "keep range"),
            ("Ctrl+s", "save"),
            ("Ctrl+Shift+s", "save as"),
            ("o", "load"),
            ("x", "clear marks"),
            ("X", "discard"),
            ("tr", if flags.take_armed { "disarm" } else { "arm" }),
            ("Esc", "back"),
        ],
        NormalScope::GraphComposition => vec![
            ("hjkl", "node"),
            ("Enter", "open"),
            ("e", "edit"),
            ("d/x", "add/remove transform"),
            ("r", "edit def"),
            ("v", "signal graph"),
            ("Esc", "back"),
        ],
        NormalScope::GraphSignal => vec![
            ("hjkl", "node"),
            ("Enter", "open"),
            ("o/r", "route"),
            ("a s/m/d", "add link"),
            ("e", "edit cable"),
            ("x/X", "unlink/all"),
            ("v", "composition"),
            ("Esc", "back"),
        ],
        NormalScope::DevicesAudio => vec![
            ("H/L", "tab"),
            ("j/k", "row"),
            ("w/b", "group"),
            ("e", "edit"),
            ("Enter", "pick/run"),
            ("r", "rescan"),
            ("Ctrl+s", "save"),
        ],
        NormalScope::DevicesMidi => vec![
            ("H/L", "tab"),
            ("j/k", "row"),
            ("w/b", "group"),
            ("e", "edit"),
            ("Enter", "pick/learn"),
            ("a", "add map"),
            ("v/r", "inv/rescan"),
            ("x/X", "del/clear"),
            ("R", "MIDI rec"),
            ("Ctrl+s", "save"),
        ],
        NormalScope::Macros => vec![
            ("h/l 1–8", "slot"),
            ("j/k", "dial/binding"),
            ("e", "edit"),
            ("a/r/&", "bind/ren/links"),
            ("Enter/v", "exact/inv"),
            ("x/X", "unbind/clear"),
        ],
        NormalScope::ArrangeEvaluated => vec![
            ("h/l", "step"),
            ("j/k", "lane"),
            ("w/b", "event"),
            ("H/L", "section"),
            ("=/-", "zoom"),
            ("Enter", "provenance"),
            ("r", "sec/lane"),
            ("f", "fold"),
            ("v", "view"),
        ],
        NormalScope::ArrangePlacements => vec![
            ("hjkl", "move"),
            ("H/L", "section"),
            ("e", "edit"),
            ("=/-", "zoom"),
            ("Enter", "open/place"),
            ("r", "sec/lane"),
            ("d/x/X", "dup/del/del sec"),
            ("y/p", "yank/paste"),
            ("m/s/f", "mute/solo/fold"),
            ("v", "view"),
        ],
        NormalScope::BankLaunch => vec![
            ("hjkl", "lane/slot"),
            ("Enter/Shift+Enter", "launch/now"),
            ("e", "reorder"),
            ("a", "add slot"),
            ("r", "phase"),
            ("X", "drop"),
            ("x", "release"),
            ("A", "audition"),
            ("v", "material"),
        ],
        NormalScope::BankMaterial => vec![
            ("j/k", "select"),
            ("Enter", "open"),
            ("r/f/F", "edit/fork/freeze"),
            ("I/X", "inspect/del"),
            ("A", "audition"),
            ("/", "find"),
            ("v", "launch"),
            ("n", "new"),
        ],
        NormalScope::Mixer => vec![
            ("h/l", "strip"),
            ("j/k", "row"),
            ("e", "edit"),
            ("Enter", "open/exact"),
            ("a", "add"),
            ("o/&", "channel/links"),
            ("m/s/b", "mute/solo/byp"),
            ("C", "clear clip"),
            ("x/X", "del item/ch"),
        ],
        NormalScope::Global => vec![
            ("Tab", "next deck"),
            (";", "menu"),
            ("g", "decks"),
            ("z", "layout"),
            ("?", "guide"),
        ],
    }
}

pub(crate) fn settings_overlay_hints(editing_values: bool) -> Vec<(&'static str, &'static str)> {
    if editing_values {
        vec![
            ("h/l H/L", "adjust"),
            ("j/k", "row"),
            ("w/b", "group"),
            ("Bksp", "reset"),
            ("Enter", "exact/toggle"),
            ("Ctrl+s", "save"),
            ("Esc", "browse"),
        ]
    } else {
        vec![
            ("j/k", "row"),
            ("w/b", "group"),
            ("e", "edit"),
            ("Enter", "exact/toggle"),
            ("a/x", "add/del dir"),
            ("F", "Finder"),
            ("Ctrl+s", "save"),
            ("r", "defaults"),
            ("Esc", "close"),
        ]
    }
}

pub(crate) fn song_props_overlay_hints(editing_values: bool) -> Vec<(&'static str, &'static str)> {
    if editing_values {
        vec![
            ("h/l H/L", "adjust"),
            ("j/k", "row"),
            ("w/b", "group"),
            ("Bksp", "reset"),
            ("Enter", "exact/rename"),
            ("u/U", "undo/redo"),
            ("Esc", "browse"),
        ]
    } else {
        vec![
            ("j/k", "row"),
            ("w/b", "group"),
            ("e", "edit"),
            ("Enter", "exact/rename"),
            ("u/U", "undo/redo"),
            ("Esc", "close"),
        ]
    }
}

pub(crate) fn help_overlay_hints(has_query: bool) -> Vec<(&'static str, &'static str)> {
    vec![
        ("H/L Tab", "tab"),
        ("j/k", "scroll"),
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
            ("y/Enter", "discard & quit"),
            ("Esc", "cancel"),
        ]
    } else {
        vec![("y/Enter", "confirm"), ("Esc", "cancel")]
    }
}

pub(crate) fn inspect_overlay_hints(assets: bool) -> Vec<(&'static str, &'static str)> {
    if assets {
        vec![("j/k", "scroll"), ("r", "reload samples"), ("Esc", "back")]
    } else {
        vec![("j/k", "scroll"), ("Esc", "back")]
    }
}

pub(crate) fn tutorial_overlay_hints() -> Vec<(&'static str, &'static str)> {
    vec![("j/k", "lesson"), ("Enter", "try action"), ("Esc", "back")]
}

pub(crate) fn file_hub_export_hints(editing_export: bool) -> Vec<(&'static str, &'static str)> {
    if editing_export {
        vec![
            ("h/l", "cycle"),
            ("j/k", "row"),
            ("Enter", "render"),
            ("Esc", "browse"),
        ]
    } else {
        vec![("e", "edit"), ("Enter", "cycle/render")]
    }
}

pub(crate) fn file_hub_save_hints() -> Vec<(&'static str, &'static str)> {
    vec![("Enter", "run"), ("e", "edit path")]
}

pub const TUTORIAL: &[(&str, &str, &str)] = &[
    (
        "1 · Material before sound",
        "Open the Pattern deck (gp) to inspect and sculpt notes, rhythms, and value curves independent of any lane or instrument.",
        "Open Pattern Deck",
    ),
    (
        "2 · Author reusable nodes",
        "Press n (or choose New Node in the Action Palette) to create Notes, Rhythm, Values, or Euclidean material nodes.",
        "New Node",
    ),
    (
        "3 · Retain the relationship",
        "Press d to derive or wrap a node (follow harmony, mask rhythm, swing, arp, transpose, velocity, control) without expanding variants.",
        "Derive Node",
    ),
    (
        "4 · Give a sound a destination",
        "Press ni to create a unified Rack instrument (Synth, Sampler, Kit, or Modular) with its own Audio channel.",
        "New Instrument",
    ),
    (
        "5 · Bind a lane to an instrument",
        "Press nl to add an arrangement Lane with its instrument, voice slots, placements, and launch slots.",
        "New Lane",
    ),
    (
        "6 · Schedule material on the timeline",
        "Press no to place a Node onto a Lane with an explicit Song or Restart clock and harmonic context.",
        "Place Node on Arrangement",
    ),
    (
        "7 · Create a placed lane in one step",
        "Press np to create a Node, Instrument, Lane, and Arrangement placement together.",
        "New Placed Lane",
    ),
    (
        "8 · Listen and inspect",
        "Space plays the song. Press I to reveal node source dependencies and consumers.",
        "Inspect Node Dependencies",
    ),
    (
        "9 · Shape song properties",
        "Press gP to adjust song Title, BPM, Key, Scale, Length, End Rule, and Live Timing on the undo stack.",
        "Song Properties",
    ),
    (
        "10 · Save the relationships",
        "The project stores nodes, transforms, lanes, and placements—not expanded phrase banks. Press Ctrl+s or open File Hub (gf).",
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
                WorkspaceMode::Normal => "NORMAL",
                WorkspaceMode::Edit => "EDIT",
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
            UiModeKind::Edit => ChromeModeBadgeTone::Edit,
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
                ("j/k".into(), "move".into()),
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
                    ("Enter/f/S", "fire on boundary"),
                    ("x", "discard"),
                    ("Esc", "keep staging"),
                ],
                Some(RadialLeader::Interpolation) => vec![
                    ("h", "Hold"),
                    ("r", "Ramp"),
                    ("m", "node default"),
                    ("Esc", "cancel"),
                ],
                Some(RadialLeader::Window) => {
                    let mut items: Vec<(&'static str, &'static str)> =
                        crate::commands::WINDOW_PREFIX_BINDINGS
                            .iter()
                            .filter_map(|b| b.hint)
                            .collect();
                    items.push(("Esc", "cancel"));
                    items
                }
                Some(RadialLeader::ArrangeViews) => {
                    let mut items: Vec<(&'static str, &'static str)> =
                        crate::commands::ARRANGE_VIEWS_PREFIX_BINDINGS
                            .iter()
                            .filter_map(|b| b.hint)
                            .collect();
                    items.push(("Esc", "cancel"));
                    items
                }
                Some(RadialLeader::Transport) => {
                    let mut items: Vec<(&'static str, &'static str)> =
                        crate::commands::TRANSPORT_PREFIX_BINDINGS
                            .iter()
                            .filter_map(|b| {
                                let (k, desc) = b.hint?;
                                if b.verb == crate::commands::TransportVerb::ToggleTakeArmed
                                    && self.takes.armed
                                {
                                    Some((k, "disarm take"))
                                } else {
                                    Some((k, desc))
                                }
                            })
                            .collect();
                    items.push(("Esc", "cancel"));
                    items
                }
                Some(RadialLeader::Go) => crate::commands::GO_PREFIX_BINDINGS
                    .iter()
                    .filter_map(|b| b.hint)
                    .collect(),
                None => vec![
                    ("j/k", "move"),
                    ("h/l H/L", "scrub"),
                    ("0", "reset"),
                    ("=/Enter", "exact/run"),
                    (";", "bind/close"),
                    ("Bksp", "up"),
                    ("Esc", "close"),
                ],
            },
            Some(ActiveOverlay::Create { .. }) => vec![
                ("p", "placed lane"),
                ("n/r/d/v/s/g/e/a", "node/derive"),
                ("i/l/o/t", "song objects"),
                ("c/f/w/u/y", "ch/fx/send/duck/mod"),
                ("j/k", "select"),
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
                        ("j/k", "select"),
                        ("/", "filter"),
                        ("A", "audition"),
                        ("Enter", "choose"),
                        ("r/R", "reload/rescan"),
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
                ("Ctrl+Enter", "commit"),
                ("j/k", "choose"),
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
                        ("h/l H/L", "category"),
                        ("j/k", "live preview"),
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
                        ("j/k", "live preview"),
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
                ("j/k", "source row"),
                ("s/Enter", "follow source"),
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
                let mut items = vec![("H/L 1–5", "tab"), ("j/k", "select")];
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
                    ("Esc", "normal"),
                ],
                WorkspaceMode::Edit => edit_hints_for_scope(self.normal_scope()),
                WorkspaceMode::Normal if self.staging.is_some() => vec![
                    ("S/Alt+Enter", "fire"),
                    ("u", "pop"),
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
                        pattern_nudgable: self
                            .selected_node_object()
                            .is_some_and(|n| n.body.nudged(1, false).is_some()),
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

        // 1. Default demo (<= 10 lanes and <= 10 sections): no `Tab bank`.
        let mut app = App::new_in_memory(Project::demo(), path.clone()).unwrap();
        assert!(app.project().lanes.len() <= LANE_KEYS.len());
        assert!(app.project().sections.len() <= SECTION_KEYS.len());
        app.press_keys(["g", "j"]).unwrap();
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

        // 2. Exceeding 10 lanes (11 lanes): surfaces `Tab bank` in Jam hints + JamHudView.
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
        app_lanes.press_keys(["g", "j"]).unwrap();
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

        // 3. Exceeding 10 sections (11 sections, <= 10 lanes): surfaces `Tab bank` + bank 2 section!
        let mut project_secs = Project::demo();
        let mut next_id = project_secs.max_id() + 1;
        // One-bar sections placed end to end after the demo's own.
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
        app_secs.press_keys(["g", "j"]).unwrap();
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

        // Context picker does NOT support audition -> no ("A", "audition") hint.
        app.open_placement_context_picker(pl_id).unwrap();
        assert_eq!(app.mode_name(), "PICK");
        assert!(
            !app.hints().iter().any(|(k, d)| k == "A" && d == "audition"),
            "Placement context picker must not advertise audition"
        );
        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();

        // Replace lane instrument picker DOES support audition -> ("A", "audition") shown.
        app.open_replace_lane_instrument(lane_id).unwrap();
        assert_eq!(app.mode_name(), "PICK");
        assert!(
            app.hints().iter().any(|(k, d)| k == "A" && d == "audition"),
            "Instrument picker must advertise audition"
        );
    }
}
