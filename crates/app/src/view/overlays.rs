//! Semantic modal overlays (Capsule Radial, Browser, Authoring/Workflow drafts,
//! ValueInput, Picker, Event Provenance, Confirm, Tabbed & Searchable Help, Settings,
//! File Hub, and Inspect/Assets).
use crate::authoring::DraftView;
use crate::radial::{RadialOrigin, RadialPetalKind};
use crate::state::ActiveOverlay;
use crate::{
    App, BrowserView, EventInspectionView, GrooveBrowserView, PaletteView, PickerView,
    PresetBrowserView, SongPropertiesView, ValueInputView,
};
use cadence_core::music::note_name;
use cadence_core::params::{ParamRef, VoiceSlotParam};
use cadence_core::runtime::AudioSnapshot;

/// Focused domain entity descriptor used by the GPU renderer to tether keyboard-summoned (`;`)
/// Capsule Radials directly to the rendered [`HitTarget`] of the focused entity (falling back
/// to the focused deck center when off-screen).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusedEntityAnchor {
    ArrangePlacement {
        placement_id: u64,
    },
    ArrangeLane {
        lane_id: u64,
    },
    ArrangeSection {
        instance_id: u64,
    },
    PatternStep {
        step: usize,
        voice: usize,
        source_node_id: Option<u64>,
    },
    RackControlRow(usize),
    RackModulePill(usize),
    RackPatchbayNode {
        module_id: u16,
    },
    RackPatchbayCable {
        cable_id: u16,
    },
    RackZonePill(usize),
    EffectControlRow(usize),
    MixerSlot {
        rack: cadence_core::mixer::RackRef,
        slot: crate::MixerSlot,
    },
    SampleSliceOrToolbar {
        slice_index: Option<usize>,
        toolbar_index: usize,
    },
    BankLaunchSlot {
        lane_idx: usize,
        slot_idx: usize,
    },
    BankMaterialRow(usize),
    GraphNode {
        is_composition: bool,
        col: usize,
        row: usize,
    },
    MacroDial(u8),
    TakeBar(usize),
}

/// Viewport anchoring mode for an open [`RadialHaloView`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RadialAnchor {
    /// Global workspace leader radial (`g`, `t`, `z`, `Stage`) centered cleanly over the window.
    WindowCenter,
    /// Deck-scoped radial (`v` Arrange Views, off-screen fallback) centered over the focused deck.
    FocusedDeck,
    /// Keyboard-summoned (`;`) entity/parameter radial tethered to the focused entity's rendered hit rect
    /// (falling back to `FocusedDeck` center when off-screen).
    FocusedEntity(FocusedEntityAnchor),
    /// Pointer-summoned radial anchored at logical viewport coordinates `[x, y]`.
    Screen([f32; 2]),
}

/// Live semantic view of one capsule petal on an open [`RadialHaloView`] ring.
#[derive(Clone, Debug, PartialEq)]
pub enum RadialPetalKindView {
    Action {
        badge: Option<String>,
        destructive: bool,
    },
    SubRing {
        count: usize,
    },
    Sculpt {
        base_norm: f32,
        effective_norm: f32,
        default_norm: Option<f32>,
        bipolar: bool,
        discrete: bool,
        disabled: bool,
        value_label: String,
        driver_badge: Option<String>,
        automated: bool,
    },
}

/// One projected capsule petal on [`RadialHaloView`] (`<= 8` petals per ring).
#[derive(Clone, Debug, PartialEq)]
pub struct RadialPetalView {
    pub tag: Option<char>,
    pub label: String,
    pub kind: RadialPetalKindView,
    pub is_selected: bool,
}

/// Live projected snapshot of the unified Capsule Radial menu (`OverlayView::Radial`).
#[derive(Clone, Debug, PartialEq)]
pub struct RadialHaloView {
    pub title: String,
    pub subtitle: Option<String>,
    pub breadcrumb: Vec<String>,
    pub anchor: RadialAnchor,
    pub compact: bool,
    pub selected: Option<usize>,
    pub petals: Vec<RadialPetalView>,
    pub can_go_back: bool,
    /// Inline exact value buffer when `=` `ValueInput` is stacked on top of the radial.
    pub value_input_text: Option<String>,
    /// Inline units/error/preview hint when `=` `ValueInput` is stacked on top of the radial.
    pub value_input_hint: Option<String>,
}

#[derive(Clone, Debug)]
pub enum OverlayView {
    Radial(RadialHaloView),
    Browser(BrowserView),
    PresetBrowser(PresetBrowserView),
    GrooveBrowser(GrooveBrowserView),
    SongProperties(SongPropertiesView),
    Palette(PaletteView),
    Authoring(DraftView),
    ValueInput(ValueInputView),
    Picker(PickerView),
    EventInspection(EventInspectionView),
    Confirm {
        title: &'static str,
        message: String,
        confirm_label: &'static str,
        save_label: Option<&'static str>,
    },
    Help(HelpView),
    Settings(SettingsView),
    FileHub(FileHubView),
    Inspect {
        title: &'static str,
        lines: Vec<String>,
        scroll: usize,
        allow_sample_reload: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpTab {
    All,
    Navigate,
    Compose,
    Algebra,
    SoundFx,
    LiveJam,
    FilesCli,
}

impl HelpTab {
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Navigate,
        Self::Compose,
        Self::Algebra,
        Self::SoundFx,
        Self::LiveJam,
        Self::FilesCli,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Navigate => "Navigate",
            Self::Compose => "Compose",
            Self::Algebra => "Node Algebra",
            Self::SoundFx => "Sound & FX",
            Self::LiveJam => "Live & Jam",
            Self::FilesCli => "Files & CLI",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HelpEntry {
    pub tab: HelpTab,
    pub category: &'static str,
    pub keys: &'static str,
    pub summary: &'static str,
}

#[derive(Clone, Debug)]
pub struct HelpView {
    pub tabs: Vec<(&'static str, bool)>,
    pub active_tab: usize,
    pub query: String,
    pub searching: bool,
    pub scroll: usize,
    pub entries: Vec<HelpEntry>,
    pub total_entries: usize,
}

#[derive(Clone, Debug)]
pub struct SettingsRowView {
    pub group: &'static str,
    pub label: String,
    pub value: String,
    pub value_is_path: bool,
    pub detail: String,
    pub selected: bool,
    pub adjustable: bool,
}

#[derive(Clone, Debug)]
pub struct SettingsView {
    pub rows: Vec<SettingsRowView>,
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub dirty: bool,
    pub config_path: String,
    pub editing_prompt: Option<(String, String)>,
}

/// Semantic accent tone for a `FileHubRowView` badge pill.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileHubBadgeTone {
    #[default]
    Routing,
    Playhead,
    ExternalImport,
    Focus,
    Audition,
    Modulation,
    Warning,
}

#[derive(Clone, Debug)]
pub struct FileHubRowView {
    pub section: &'static str,
    pub badge: &'static str,
    pub badge_tone: FileHubBadgeTone,
    pub label: String,
    pub value: String,
    pub detail: String,
    pub selected: bool,
    pub is_action: bool,
    pub is_dir: bool,
}

#[derive(Clone, Debug)]
pub struct FileHubView {
    pub tabs: Vec<(&'static str, bool)>,
    pub active_tab: crate::FileHubTab,
    pub current_dir: String,
    pub query: String,
    pub searching: bool,
    pub editing_field: Option<String>,
    pub rows: Vec<FileHubRowView>,
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub preview: String,
    pub export_summary: Option<crate::ExportSummary>,
}

pub use crate::commands::HELP_ENTRIES;

impl App {
    fn filtered_help_entries(&self) -> Vec<HelpEntry> {
        let active_tab = self.help_ui.tab.min(HelpTab::ALL.len() - 1);
        let tab_filter = HelpTab::ALL[active_tab];
        let query = self.help_ui.query.trim();
        let q_lower = query.to_ascii_lowercase();
        HELP_ENTRIES
            .iter()
            .copied()
            .filter(|e| {
                let tab_ok =
                    !q_lower.is_empty() || tab_filter == HelpTab::All || e.tab == tab_filter;
                if !tab_ok {
                    return false;
                }
                if q_lower.is_empty() {
                    return true;
                }
                q_lower.split_whitespace().all(|tok| {
                    e.category.to_ascii_lowercase().contains(tok)
                        || e.keys.to_ascii_lowercase().contains(tok)
                        || e.summary.to_ascii_lowercase().contains(tok)
                        || e.tab.label().to_ascii_lowercase().contains(tok)
                })
            })
            .collect()
    }

    pub(crate) fn help_entry_count(&self) -> usize {
        self.filtered_help_entries().len()
    }

    pub(crate) fn build_help_view(&self) -> HelpView {
        let active_tab = self.help_ui.tab.min(HelpTab::ALL.len() - 1);
        let entries = self.filtered_help_entries();
        let tabs = HelpTab::ALL
            .iter()
            .enumerate()
            .map(|(i, t)| (t.label(), i == active_tab))
            .collect();
        HelpView {
            tabs,
            active_tab,
            query: self.help_ui.query.clone(),
            searching: self.help_ui.searching,
            scroll: self
                .help_ui
                .overlay_scroll
                .min(entries.len().saturating_sub(1)),
            total_entries: HELP_ENTRIES.len(),
            entries,
        }
    }

    pub(crate) fn build_settings_view(&self) -> SettingsView {
        let preset_name = match self.config.default_preset {
            1 => "1 · Compose (Arrange + Pattern)",
            2 => "2 · Perform (Arrange + Launchpad)",
            3 => "3 · Sound (Instrument + Pattern)",
            4 => "4 · Mix (Arrange + Mixer)",
            _ => "1 · Compose",
        };
        let default_scale_label = cadence_core::music::named_scale(&self.config.default_scale)
            .map(|s| cadence_core::music::scale_label(&s))
            .unwrap_or("Natural Minor")
            .to_string();
        let mut rows: Vec<SettingsRowView> = crate::SettingsCoreRow::ALL
            .into_iter()
            .map(|row| {
                let (label, value, detail) = match row {
                    crate::SettingsCoreRow::Theme => (
                        "GPU Theme",
                        self.config.theme.label().to_string(),
                        "Switches all GPU decks, cables, meters & HUDs immediately",
                    ),
                    crate::SettingsCoreRow::FontFamily => (
                        "GPU Font",
                        self.config.font_family.label().to_string(),
                        "Switches embedded monospace vector typeface (Intel One / JetBrains)",
                    ),
                    crate::SettingsCoreRow::UiScale => (
                        "UI Scale",
                        format!("{:.0}%", self.config.ui_scale * 100.0),
                        "Scales typography, chrome, and spacing across 85%–150%",
                    ),
                    crate::SettingsCoreRow::Preset => (
                        "Startup Layout",
                        preset_name.to_string(),
                        "Default deck layout preset applied on launch (Click to cycle)",
                    ),
                    crate::SettingsCoreRow::Monitor => (
                        "Output Monitor",
                        if self.config.show_output_monitor {
                            "Visible".into()
                        } else {
                            "Hidden".into()
                        },
                        "Show the compact bottom Output oscilloscope & peak meter strip (G → Output)",
                    ),
                    crate::SettingsCoreRow::TopBarCpu => (
                        "Top-Bar DSP CPU",
                        if self.config.show_top_bar_cpu {
                            "Visible".into()
                        } else {
                            "Hidden".into()
                        },
                        "Show the fixed-width DSP CPU load pill in the top bar",
                    ),
                    crate::SettingsCoreRow::TopBarMeter => (
                        "Top-Bar Stereo Meter",
                        self.config.top_bar_meter.label().to_string(),
                        "Compact L/R bar in the top bar (Auto hides when Output is shown)",
                    ),
                    crate::SettingsCoreRow::ArrangeLaneMeters => (
                        "Arrange Lane Meters",
                        if self.config.show_arrange_lane_meters {
                            "Visible".into()
                        } else {
                            "Hidden".into()
                        },
                        "Show compact vertical L/R peak meter pills in Arrange lane gutters",
                    ),
                    crate::SettingsCoreRow::KeyHints => (
                        "Contextual Key Hints",
                        if self.config.show_key_hints {
                            "Visible".into()
                        } else {
                            "Hidden".into()
                        },
                        "Show live mode & deck shortcut hints in the footer bar",
                    ),
                    crate::SettingsCoreRow::Follow => (
                        "Viewport Follow",
                        self.config.default_follow.label().to_string(),
                        "Auto-scroll Arrange & Pattern pages while playing (T pie)",
                    ),
                    crate::SettingsCoreRow::AutoRecord => (
                        "Auto-Record Takes",
                        if self.config.auto_record_takes {
                            "On".into()
                        } else {
                            "Off".into()
                        },
                        "Auto-arm take recording on Space · T pie toggles live",
                    ),
                    crate::SettingsCoreRow::DefaultBpm => (
                        "Default Tempo",
                        format!("{:.0} BPM", self.config.default_bpm),
                        "Starting BPM (20–300) for new blank projects · Click for exact",
                    ),
                    crate::SettingsCoreRow::DefaultRoot => (
                        "Default Key",
                        format!(
                            "{} (MIDI {})",
                            note_name(self.config.default_root_midi),
                            self.config.default_root_midi
                        ),
                        "Starting root note (C1–C6 / MIDI 24–84) for new projects · Click for exact",
                    ),
                    crate::SettingsCoreRow::DefaultScale => (
                        "Default Scale",
                        default_scale_label.clone(),
                        "Starting scale (13 named scales) for new blank projects · Click to cycle",
                    ),
                    crate::SettingsCoreRow::LaunchQuantize => (
                        "Launch Quantize",
                        self.project().timing.launch.label(self.project()),
                        "now/beat/bar/bars/cycle · Click to cycle · c picks Cycle node",
                    ),
                    crate::SettingsCoreRow::EditTiming => (
                        "Live Edit Timing",
                        match self.project().timing.edits {
                            cadence_core::material::EditTiming::Now => "Now (next step)".into(),
                            cadence_core::material::EditTiming::Launch => {
                                "Follow Launch Quantize".into()
                            }
                        },
                        "When live edits land while playing (Click to toggle · T pie)",
                    ),
                    crate::SettingsCoreRow::LateTolerance => (
                        "Late Tolerance",
                        format!(
                            "{} step{}",
                            self.project().timing.late_tolerance_steps,
                            if self.project().timing.late_tolerance_steps == 1 {
                                ""
                            } else {
                                "s"
                            }
                        ),
                        "Steps after a boundary still caught as on-time (0–4 · Click for exact)",
                    ),
                };
                SettingsRowView {
                    group: row.group(),
                    label: label.into(),
                    value,
                    value_is_path: false,
                    detail: detail.into(),
                    selected: false,
                    adjustable: true,
                }
            })
            .collect();

        rows.push(SettingsRowView {
            group: "ASSET DIRECTORIES",
            label: "Sample Directories (sample_dirs)".into(),
            value: if self.config.sample_dirs.is_empty() {
                "Defaults only · [a] Add".into()
            } else {
                format!("{} custom · [a] Add", self.config.sample_dirs.len())
            },
            value_is_path: false,
            detail: "Click or press a to add folder path · F Finder folder · auto-rescans Sample Browser"
                .into(),
            selected: false,
            adjustable: false,
        });
        for dir in &self.config.sample_dirs {
            rows.push(SettingsRowView {
                group: "ASSET DIRECTORIES",
                label: "↪ Sample Dir".into(),
                value: dir.clone(),
                value_is_path: true,
                detail: "x remove · a add another · Ctrl+s saves config.json".into(),
                selected: false,
                adjustable: false,
            });
        }
        rows.push(SettingsRowView {
            group: "ASSET DIRECTORIES",
            label: "Preset Directories (preset_dirs)".into(),
            value: if self.config.preset_dirs.is_empty() {
                "Defaults only · [a] Add".into()
            } else {
                format!("{} custom · [a] Add", self.config.preset_dirs.len())
            },
            value_is_path: false,
            detail: "Click or press a to add folder path · F Finder folder · auto-reloads Preset Catalog"
                .into(),
            selected: false,
            adjustable: false,
        });
        for dir in &self.config.preset_dirs {
            rows.push(SettingsRowView {
                group: "ASSET DIRECTORIES",
                label: "↪ Preset Dir".into(),
                value: dir.clone(),
                value_is_path: true,
                detail: "x remove · a add another · Ctrl+s saves config.json".into(),
                selected: false,
                adjustable: false,
            });
        }

        let cursor = self.settings_ui.cursor.min(rows.len().saturating_sub(1));
        if let Some(row) = rows.get_mut(cursor) {
            row.selected = true;
        }
        let editing_prompt = self.settings_ui.editing.as_ref().map(|(kind, buf)| {
            let label = match kind {
                crate::SettingsDirKind::SampleDirs => "ADD SAMPLE DIR",
                crate::SettingsDirKind::PresetDirs => "ADD PRESET DIR",
            };
            (label.to_string(), buf.clone())
        });
        SettingsView {
            rows,
            cursor,
            scroll_offset: self.settings_ui.scroll_offset,
            dirty: self.settings_ui.config_dirty,
            config_path: self.io.config_path().display().to_string(),
            editing_prompt,
        }
    }

    pub(crate) fn build_file_hub_view(&self) -> Option<FileHubView> {
        let hub = self.overlays.file_hub()?;
        let tabs = crate::FileHubTab::ALL
            .iter()
            .map(|&t| (t.label(), t == hub.tab))
            .collect();

        let (rows, preview) = match hub.tab {
            crate::FileHubTab::Quick | crate::FileHubTab::Browse | crate::FileHubTab::Import => {
                let cursor = if hub.entries.is_empty() {
                    0
                } else {
                    hub.cursor.min(hub.entries.len() - 1)
                };
                let rows =
                    hub.entries
                        .iter()
                        .enumerate()
                        .map(|(i, e)| {
                            let badge_tone = match e.kind {
                                crate::FileEntryKind::NewProject
                                | crate::FileEntryKind::Example => FileHubBadgeTone::Playhead,
                                crate::FileEntryKind::ExternalImport(_) => {
                                    FileHubBadgeTone::ExternalImport
                                }
                                crate::FileEntryKind::Bundle => FileHubBadgeTone::Focus,
                                crate::FileEntryKind::Take => FileHubBadgeTone::Audition,
                                crate::FileEntryKind::RackPreset
                                | crate::FileEntryKind::FilterGrooveBank
                                | crate::FileEntryKind::MidiProfile => FileHubBadgeTone::Modulation,
                                crate::FileEntryKind::Dir | crate::FileEntryKind::ParentDir => {
                                    FileHubBadgeTone::Warning
                                }
                                crate::FileEntryKind::Project => FileHubBadgeTone::Routing,
                            };
                            FileHubRowView {
                                section: e.section,
                                badge: e.kind.badge(),
                                badge_tone,
                                label: e.label.clone(),
                                value: String::new(),
                                detail: e.detail.clone(),
                                selected: i == cursor,
                                is_action: e.kind == crate::FileEntryKind::NewProject,
                                is_dir: matches!(
                                    e.kind,
                                    crate::FileEntryKind::Dir | crate::FileEntryKind::ParentDir
                                ),
                            }
                        })
                        .collect();
                let preview = hub
                    .entries
                    .get(cursor)
                    .and_then(|e| hub.preview_cache.get(&e.path).cloned())
                    .unwrap_or_else(|| match hub.tab {
                        crate::FileHubTab::Import => {
                            let formats: Vec<&str> = self
                                .io
                                .supported_import_formats()
                                .into_iter()
                                .map(|spec| spec.label)
                                .collect();
                            if formats.is_empty() {
                                "Select an Instrument preset, Groove bank, or MIDI profile · press F for native Finder"
                                    .into()
                            } else {
                                format!(
                                    "Select a {} song, Instrument preset, Groove bank, or MIDI profile · press F for native Finder",
                                    formats.join("/")
                                )
                            }
                        }
                        crate::FileHubTab::Browse => {
                            "Browse folders & projects · Backspace parent · ~ home · . project · F Finder"
                                .into()
                        }
                        _ => {
                            "Start a new project or open a recent song, demo, or take · 2 Browse · F Finder"
                                .into()
                        }
                    });
                (rows, preview)
            }
            crate::FileHubTab::Save => {
                let save_label = if self.doc.is_untitled() {
                    format!("Save ({})", hub.save_as_path)
                } else {
                    format!(
                        "Quick Save ({}{})",
                        self.doc.save_path().display(),
                        if self.dirty() {
                            " · modified"
                        } else {
                            " · clean"
                        }
                    )
                };
                let rows = vec![
                    FileHubRowView {
                        section: "PROJECT FILE",
                        badge: "SAVE",
                        badge_tone: FileHubBadgeTone::Focus,
                        label: "Save Current Project".into(),
                        value: save_label,
                        detail: "Atomic write of nodes, lanes, sections, placements & mixer".into(),
                        selected: hub.cursor == 0,
                        is_action: true,
                        is_dir: false,
                    },
                    FileHubRowView {
                        section: "PROJECT FILE",
                        badge: "PATH",
                        badge_tone: FileHubBadgeTone::Routing,
                        label: "Save Project As".into(),
                        value: hub.save_as_path.clone(),
                        detail: "Click or press Enter to write JSON · F Finder Save As".into(),
                        selected: hub.cursor == 1,
                        is_action: false,
                        is_dir: false,
                    },
                    FileHubRowView {
                        section: "PORTABLE PACKAGE",
                        badge: "BUNDLE",
                        badge_tone: FileHubBadgeTone::Focus,
                        label: "Export Portable Bundle".into(),
                        value: hub.bundle_dir.clone(),
                        detail: "Copies all Rack Sampler audio into ./samples/ + project.json (F pick folder)".into(),
                        selected: hub.cursor == 2,
                        is_action: true,
                        is_dir: true,
                    },
                    FileHubRowView {
                        section: "REUSABLE ASSETS",
                        badge: "PRESET",
                        badge_tone: FileHubBadgeTone::Modulation,
                        label: "Save Active Instrument Preset".into(),
                        value: hub.preset_path.clone(),
                        detail: "Export selected Rack instrument as .preset.json"
                            .into(),
                        selected: hub.cursor == 3,
                        is_action: false,
                        is_dir: false,
                    },
                    FileHubRowView {
                        section: "REUSABLE ASSETS",
                        badge: "MIDI",
                        badge_tone: FileHubBadgeTone::Modulation,
                        label: "Save Active MIDI Profile".into(),
                        value: hub.midi_profile_path.clone(),
                        detail: "Export active device profile + user MIDI Learn mappings".into(),
                        selected: hub.cursor == 4,
                        is_action: false,
                        is_dir: false,
                    },
                    FileHubRowView {
                        section: "LIVE TAKE",
                        badge: "TAKE",
                        badge_tone: FileHubBadgeTone::Audition,
                        label: "Save Active Live Take".into(),
                        value: hub.take_path.clone(),
                        detail: "Export active or most recent take (.take.jsonl) · Click or Enter · F Finder"
                            .into(),
                        selected: hub.cursor == 5,
                        is_action: false,
                        is_dir: false,
                    },
                ];
                let preview = match hub.cursor {
                    2 => "Portable Bundle gathers every referenced audio sample into <dir>/samples/ with relative links for easy sharing.".into(),
                    3 => "Saves the active Rack instrument to a standalone reusable JSON preset.".into(),
                    4 => "Saves your active controller profile and custom MIDI Learn mappings as a portable JSON file.".into(),
                    5 => match self.current_take() {
                        Some(t) => format!("Saves live take ({} bars · {} changes) as portable .take.jsonl", t.bars(), t.events.len()),
                        None => "No live take recorded yet · press T for Transport Pie to arm take recording, or load a .take.jsonl in Open/Import.".into(),
                    },
                    _ => format!("Active project: \"{}\" · {} bars @ {:.1} BPM · {} racks", self.doc.project().title, self.doc.project().bars.get(), self.doc.project().bpm.as_f64(), self.doc.project().racks.len()),
                };
                (rows, preview)
            }
            crate::FileHubTab::Export => {
                let bar_map = self.doc.project().bar_map();
                let scope_text = match hub.export_scope {
                    crate::ExportScopeKind::FullSong => {
                        format!("Full Song ({} bars)", self.doc.project().bars.get())
                    }
                    crate::ExportScopeKind::LoopRegion => match self.playing_loop() {
                        Some((s, e)) => {
                            let b0 = bar_map.bar_at_step(u64::from(s)).bar + 1;
                            let b1 = bar_map.bars_covering(u64::from(e)).max(b0);
                            format!("Loop Region (B{b0:02}–{b1:02})")
                        }
                        None => {
                            format!(
                                "Loop Region (none → full {} bars)",
                                self.doc.project().bars.get()
                            )
                        }
                    },
                    crate::ExportScopeKind::CustomBars => {
                        format!("Custom ({} bars · +/- adjusts)", hub.export_custom_bars)
                    }
                    crate::ExportScopeKind::ActiveTake => match self.current_take() {
                        Some(t) => format!("Active Take ({} bars)", t.bars()),
                        None => "Active Take (no take recorded yet)".into(),
                    },
                };
                let voice_rack_count = self
                    .doc
                    .project()
                    .racks
                    .iter()
                    .filter(|r| r.is_voice())
                    .count();
                let dest_detail = match hub.export_mode {
                    crate::ExportMode::MasterWav => {
                        "16-bit PCM stereo WAV · Click to edit path · F Finder Save".into()
                    }
                    crate::ExportMode::MasterAndStems => format!(
                        "Writes 00-Master.wav + {voice_rack_count} isolated Voice Rack stems · F pick folder"
                    ),
                };
                let rows = vec![
                    FileHubRowView {
                        section: "RENDER FORMAT",
                        badge: "MODE",
                        badge_tone: FileHubBadgeTone::Routing,
                        label: "Export Mode".into(),
                        value: hub.export_mode.label().into(),
                        detail: "Click or ←/→ toggles Master Stereo WAV vs Master + Per-Channel Stems".into(),
                        selected: hub.cursor == 0,
                        is_action: false,
                        is_dir: false,
                    },
                    FileHubRowView {
                        section: "RENDER FORMAT",
                        badge: "SCOPE",
                        badge_tone: FileHubBadgeTone::Routing,
                        label: "Time Range".into(),
                        value: scope_text,
                        detail: "Click or ←/→ cycles Full Song / Loop Region / Custom Bars / Active Take · +/- custom bars".into(),
                        selected: hub.cursor == 1,
                        is_action: false,
                        is_dir: false,
                    },
                    FileHubRowView {
                        section: "RENDER FORMAT",
                        badge: "RATE",
                        badge_tone: FileHubBadgeTone::Routing,
                        label: "Sample Rate".into(),
                        value: format!("{} Hz", hub.export_sample_rate),
                        detail: "Click or ←/→ cycles 44,100 Hz / 48,000 Hz / 96,000 Hz".into(),
                        selected: hub.cursor == 2,
                        is_action: false,
                        is_dir: false,
                    },
                    FileHubRowView {
                        section: "DESTINATION",
                        badge: if hub.export_mode == crate::ExportMode::MasterWav {
                            "WAV"
                        } else {
                            "DIR"
                        },
                        badge_tone: if hub.export_mode == crate::ExportMode::MasterWav {
                            FileHubBadgeTone::Routing
                        } else {
                            FileHubBadgeTone::Warning
                        },
                        label: "Output Path".into(),
                        value: hub.export_dest.clone(),
                        detail: dest_detail,
                        selected: hub.cursor == 3,
                        is_action: false,
                        is_dir: hub.export_mode == crate::ExportMode::MasterAndStems,
                    },
                    FileHubRowView {
                        section: "EXECUTE",
                        badge: "RUN",
                        badge_tone: FileHubBadgeTone::Playhead,
                        label: match hub.export_mode {
                            crate::ExportMode::MasterWav => "▶ Render Stereo WAV Now".into(),
                            crate::ExportMode::MasterAndStems => {
                                format!("▶ Render Master + {voice_rack_count} Stems Now")
                            }
                        },
                        value: "Enter".into(),
                        detail: "Offline deterministic render through the production mixer & FX graph".into(),
                        selected: hub.cursor == 4,
                        is_action: true,
                        is_dir: false,
                    },
                ];
                let preview = if self.ready() {
                    format!(
                        "Ready to render \"{}\" @ {:.1} BPM · 32-bit float mix, 16-bit PCM WAV output",
                        self.doc.project().title,
                        self.doc.project().bpm.as_f64()
                    )
                } else {
                    "Missing sample assets · inspect Sample Assets from Action Palette (:) before exporting".into()
                };
                (rows, preview)
            }
        };

        Some(FileHubView {
            tabs,
            active_tab: hub.tab,
            current_dir: hub.dir.display().to_string(),
            query: hub.query.clone(),
            searching: hub.searching,
            editing_field: hub.editing_field.clone(),
            rows,
            cursor: hub.cursor,
            scroll_offset: hub.scroll_offset,
            preview,
            export_summary: self.last_export_summary.clone(),
        })
    }

    pub(crate) fn inspect_overlay_lines(&self) -> Vec<String> {
        let report = if self.show_assets() {
            crate::InspectionReport::Assets(self.inspect_assets())
        } else {
            crate::InspectionReport::Node(Box::new(self.inspect(None)))
        };
        report.format_lines()
    }

    pub(crate) fn build_radial_halo_view(
        &self,
        snapshot: &AudioSnapshot,
    ) -> Option<RadialHaloView> {
        let (state, inline_val) = self.overlays.radial_with_inline_value_input()?;
        let ring = state.active_ring()?;
        let query_time = self.live_query_time(snapshot);
        let mut cache = crate::view::live_params::LiveParamCache::for_snapshot(snapshot);
        let selected =
            (!ring.petals.is_empty() && ring.hover_active).then(|| ring.clamped_cursor());

        let petals = ring
            .petals
            .iter()
            .enumerate()
            .map(|(idx, petal)| {
                let (label, kind) = match &petal.kind {
                    RadialPetalKind::Action {
                        badge, destructive, ..
                    } => (
                        petal.label.clone(),
                        RadialPetalKindView::Action {
                            badge: badge.clone(),
                            destructive: *destructive,
                        },
                    ),
                    RadialPetalKind::SubRing { petals: sub, .. } => (
                        petal.label.clone(),
                        RadialPetalKindView::SubRing { count: sub.len() },
                    ),
                    RadialPetalKind::Sculpt {
                        address,
                        label_override,
                        disabled,
                    } => {
                        let default_norm = self
                            .default_param_native(*address)
                            .and_then(|v| self.normalized_for_native(*address, v));
                        let (base_norm, effective_norm, value_label, is_dynamic) = if *disabled {
                            (0.0, 0.0, "Empty".into(), false)
                        } else if let ParamRef::Out {
                            rack,
                            param: cadence_core::mixer::OutParam::Gain,
                        } = *address
                        {
                            let base_gain = self.read_param_native(*address).unwrap_or(1.0);
                            let base_n = cadence_core::mixer::OutParam::Gain
                                .normalize(base_gain)
                                .clamp(0.0, 1.0);
                            let (eff_gain, _scale, dynamic) = self.evaluate_effective_rack_gain_at(
                                rack, base_gain, query_time, &mut cache,
                            );
                            (
                                base_n,
                                cadence_core::mixer::OutParam::Gain
                                    .normalize(eff_gain)
                                    .clamp(0.0, 1.0),
                                cadence_core::dsp::format_gain_db(eff_gain),
                                dynamic,
                            )
                        } else {
                            let live_norm =
                                self.evaluate_live_param_cached(*address, query_time, &mut cache);
                            let raw_native = self.read_param_native(*address);
                            let base_n = self
                                .read_param_normalized(*address)
                                .or(default_norm)
                                .unwrap_or(0.0)
                                .clamp(0.0, 1.0);
                            let eff_n = live_norm.unwrap_or(base_n).clamp(0.0, 1.0);
                            let is_inherited_unset = live_norm.is_none()
                                && raw_native.is_none()
                                && matches!(
                                    address,
                                    ParamRef::Section { .. }
                                        | ParamRef::Lane {
                                            slot: VoiceSlotParam::Feel,
                                            ..
                                        }
                                );
                            let value_label = if let Some(ln) = live_norm {
                                self.format_param_normalized_value(*address, ln)
                            } else if is_inherited_unset {
                                "Inherited".into()
                            } else if let Some(native) = raw_native {
                                self.format_param(*address, native)
                            } else {
                                self.format_param_normalized_value(*address, eff_n)
                            };
                            (base_n, eff_n, value_label, live_norm.is_some())
                        };
                        let pills = self.param_driver_pills_cached(*address, &mut cache);
                        let automated = is_dynamic || !pills.is_empty();
                        let driver_badge = pills.into_iter().next().map(|pill| {
                            if pill.chars().count() > 7 {
                                if matches!(address, ParamRef::Macro { .. })
                                    || (!pill.starts_with('§') && !pill.starts_with('‡'))
                                {
                                    "MOD".into()
                                } else {
                                    let short: String = pill.chars().take(6).collect();
                                    format!("{short}…")
                                }
                            } else {
                                pill
                            }
                        });
                        let display_label = label_override
                            .clone()
                            .unwrap_or_else(|| petal.label.clone());
                        (
                            display_label,
                            RadialPetalKindView::Sculpt {
                                base_norm,
                                effective_norm,
                                default_norm,
                                bipolar: address.is_bipolar(),
                                discrete: address.is_discrete(),
                                disabled: *disabled,
                                value_label,
                                driver_badge,
                                automated,
                            },
                        )
                    }
                    RadialPetalKind::NoteSculpt {
                        node_id,
                        step,
                        field,
                    } => {
                        let (base_norm, default_norm, value_label, disabled) =
                            match self.read_note_sculpt_field(*node_id, *step, *field) {
                                Some((norm, def, label)) => (norm, Some(def), label, false),
                                None => (0.0, None, "Empty".into(), true),
                            };
                        (
                            petal.label.clone(),
                            RadialPetalKindView::Sculpt {
                                base_norm,
                                effective_norm: base_norm,
                                default_norm,
                                bipolar: false,
                                discrete: false,
                                disabled,
                                value_label,
                                driver_badge: None,
                                automated: false,
                            },
                        )
                    }
                };
                RadialPetalView {
                    tag: petal.tag,
                    label,
                    kind,
                    is_selected: selected == Some(idx),
                }
            })
            .collect();

        let (anchor, compact) = match state.origin {
            RadialOrigin::Keyboard => {
                let anchor = match state.leader() {
                    Some(
                        crate::RadialLeader::Go
                        | crate::RadialLeader::Transport
                        | crate::RadialLeader::Window
                        | crate::RadialLeader::Stage,
                    ) => RadialAnchor::WindowCenter,
                    Some(crate::RadialLeader::Lens) => RadialAnchor::FocusedDeck,
                    Some(crate::RadialLeader::Interpolation) | None => self
                        .focused_entity_anchor(&state.target)
                        .map_or(RadialAnchor::FocusedDeck, RadialAnchor::FocusedEntity),
                };
                (anchor, true)
            }
            RadialOrigin::Pointer { x, y } => (RadialAnchor::Screen([x, y]), true),
        };

        let (value_input_text, value_input_hint) = if inline_val.is_some() {
            if let Some(viv) = self.value_input_view() {
                let hint = viv.error.or(viv.live_preview).unwrap_or(viv.units_hint);
                (Some(viv.input), Some(hint))
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        Some(RadialHaloView {
            title: state.crown_title(),
            subtitle: ring.subtitle.clone(),
            breadcrumb: state.breadcrumb(),
            anchor,
            compact,
            selected,
            petals,
            can_go_back: state.can_go_back(),
            value_input_text,
            value_input_hint,
        })
    }

    fn focused_entity_anchor(&self, target: &crate::RadialTarget) -> Option<FocusedEntityAnchor> {
        use crate::commands::NormalScope;
        use crate::{RackTab, RadialTarget};
        use cadence_core::macros::MAX_PROJECT_MACROS;

        let scope = self.normal_scope();
        match target {
            RadialTarget::ArrangePlacement { placement_id, .. } => {
                Some(FocusedEntityAnchor::ArrangePlacement {
                    placement_id: *placement_id,
                })
            }
            RadialTarget::ArrangeLane { lane_id } => {
                Some(FocusedEntityAnchor::ArrangeLane { lane_id: *lane_id })
            }
            RadialTarget::ArrangeSection { instance_id } => {
                Some(FocusedEntityAnchor::ArrangeSection {
                    instance_id: *instance_id,
                })
            }
            RadialTarget::PatternStep { node_id, step } => {
                if scope == NormalScope::Bank && self.bank_target_is_material() {
                    return self
                        .visible_nodes()
                        .into_iter()
                        .position(|n| n.id == *node_id)
                        .map(FocusedEntityAnchor::BankMaterialRow);
                }
                let source_node_id = self.node(*node_id).and_then(|n| {
                    let srcs = n.body.sources();
                    srcs.get(
                        self.workspace
                            .pattern_state()
                            .source_cursor
                            .min(srcs.len().saturating_sub(1)),
                    )
                    .copied()
                });
                Some(FocusedEntityAnchor::PatternStep {
                    step: *step,
                    voice: self.note_voice,
                    source_node_id,
                })
            }
            RadialTarget::RackCable { cable_id, .. } => {
                Some(FocusedEntityAnchor::RackPatchbayCable {
                    cable_id: *cable_id,
                })
            }
            RadialTarget::RackModule {
                rack_id,
                zone_id,
                module_id,
            } => {
                if self.workspace.rack_ui().tab == RackTab::Patchbay {
                    Some(FocusedEntityAnchor::RackPatchbayNode {
                        module_id: *module_id,
                    })
                } else {
                    let pill_idx = self
                        .voice_patch(*rack_id)
                        .and_then(|patch| patch.zone(*zone_id).map(|z| (patch, z)))
                        .map_or(self.workspace.rack_ui().panel_slot, |(patch, zone)| {
                            let pills = crate::rack::rack_panel_pills(patch, zone);
                            self.workspace
                                .rack_ui()
                                .panel_slot
                                .min(pills.len().saturating_sub(1))
                        });
                    Some(FocusedEntityAnchor::RackModulePill(pill_idx))
                }
            }
            RadialTarget::RackZone { rack_id, .. } => {
                let z_idx = self
                    .voice_patch(*rack_id)
                    .map_or(0, |patch| self.active_zone_index(patch));
                Some(FocusedEntityAnchor::RackZonePill(z_idx))
            }
            RadialTarget::Effect { .. } => match scope {
                NormalScope::Mixer => Some(FocusedEntityAnchor::MixerSlot {
                    rack: self.selected_rack,
                    slot: self.view_state.mixer_slot,
                }),
                NormalScope::DetailRackBus => Some(FocusedEntityAnchor::RackControlRow(
                    self.workspace.control_cursor(),
                )),
                _ => Some(FocusedEntityAnchor::EffectControlRow(
                    self.workspace.control_cursor(),
                )),
            },
            RadialTarget::MixerRack { rack } => match scope {
                NormalScope::DetailRackBus => Some(FocusedEntityAnchor::RackControlRow(
                    self.workspace.control_cursor(),
                )),
                _ => Some(FocusedEntityAnchor::MixerSlot {
                    rack: *rack,
                    slot: self.view_state.mixer_slot,
                }),
            },
            RadialTarget::Sample { slice_index, .. } => {
                Some(FocusedEntityAnchor::SampleSliceOrToolbar {
                    slice_index: *slice_index,
                    toolbar_index: self.sample_ui.toolbar_field.index(),
                })
            }
            RadialTarget::Bank { lane_idx, slot_idx } => match slot_idx {
                Some(s) => Some(FocusedEntityAnchor::BankLaunchSlot {
                    lane_idx: *lane_idx,
                    slot_idx: *s,
                }),
                None => self
                    .visible_nodes()
                    .into_iter()
                    .position(|n| Some(n.id) == self.selected_node)
                    .map(FocusedEntityAnchor::BankMaterialRow),
            },
            RadialTarget::GraphNode {
                is_composition,
                col,
                row,
            } => Some(FocusedEntityAnchor::GraphNode {
                is_composition: *is_composition,
                col: *col,
                row: *row,
            }),
            RadialTarget::MacroSlot { index } => Some(FocusedEntityAnchor::MacroDial(
                (*index).min(MAX_PROJECT_MACROS.saturating_sub(1) as u8),
            )),
            RadialTarget::ChainStage { .. } => None,
            RadialTarget::FocusedParam { .. } => match scope {
                NormalScope::Mixer => Some(FocusedEntityAnchor::MixerSlot {
                    rack: self.selected_rack,
                    slot: self.view_state.mixer_slot,
                }),
                NormalScope::DetailRackPanel
                | NormalScope::DetailRackZones
                | NormalScope::DetailRackBus => Some(FocusedEntityAnchor::RackControlRow(
                    self.workspace.control_cursor(),
                )),
                NormalScope::DetailRackPatchbay => self
                    .workspace
                    .rack_ui()
                    .patchbay_cable_id
                    .map(|cable_id| FocusedEntityAnchor::RackPatchbayCable { cable_id })
                    .or_else(|| {
                        if let Some(rack_id) = self.detail_voice_rack_id() {
                            self.active_rack_zone(rack_id)
                                .and_then(|z| self.focused_patchbay_module_in(z))
                                .map(|module_id| FocusedEntityAnchor::RackPatchbayNode {
                                    module_id,
                                })
                        } else {
                            None
                        }
                    }),
                NormalScope::DetailEffect | NormalScope::DetailFilterEffect => Some(
                    FocusedEntityAnchor::EffectControlRow(self.workspace.control_cursor()),
                ),
                NormalScope::Sample => Some(FocusedEntityAnchor::SampleSliceOrToolbar {
                    slice_index: None,
                    toolbar_index: self.sample_ui.toolbar_field.index(),
                }),
                NormalScope::Macros => Some(FocusedEntityAnchor::MacroDial(
                    self.view_state
                        .macro_cursor
                        .min(MAX_PROJECT_MACROS.saturating_sub(1)) as u8,
                )),
                NormalScope::GraphComposition => Some(FocusedEntityAnchor::GraphNode {
                    is_composition: true,
                    col: self.view_state.composition_col,
                    row: self.view_state.composition_row,
                }),
                _ if crate::commands::ScopeSet::PatternAll.matches(scope) => {
                    Some(FocusedEntityAnchor::PatternStep {
                        step: self.workspace.pattern_state().cursor,
                        voice: self.note_voice,
                        source_node_id: None,
                    })
                }
                _ => None,
            },
            RadialTarget::TileLens { .. }
            | RadialTarget::AddTile
            | RadialTarget::AddRackEffect { .. }
            | RadialTarget::AddRackModulator { .. }
            | RadialTarget::RackModulator { .. }
            | RadialTarget::AddRackModLink { .. }
            | RadialTarget::BranchPattern { .. }
            | RadialTarget::MaterialNode { .. }
            | RadialTarget::NewMaterial { .. } => None,
            RadialTarget::DeckGeneric { deck } => match deck {
                crate::layout::DeckKind::Take => {
                    Some(FocusedEntityAnchor::TakeBar(self.session.takes.cursor_bar))
                }
                _ => None,
            },
            RadialTarget::Leader(_) => match scope {
                _ if crate::commands::ScopeSet::PatternAll.matches(scope) => {
                    Some(FocusedEntityAnchor::PatternStep {
                        step: self.workspace.pattern_state().cursor,
                        voice: self.note_voice,
                        source_node_id: None,
                    })
                }
                _ => None,
            },
        }
    }

    pub(super) fn build_overlay_view(&self, snapshot: &AudioSnapshot) -> Option<OverlayView> {
        match self.overlays.top()? {
            ActiveOverlay::Confirm(_) => {
                let (title, fallback) = self.confirm_prompt()?;
                let message = self
                    .confirm_detail()
                    .unwrap_or_else(|| fallback.to_string());
                let (confirm_label, save_label) =
                    self.confirm_button_labels().unwrap_or(("Confirm", None));
                Some(OverlayView::Confirm {
                    title,
                    message,
                    confirm_label,
                    save_label,
                })
            }
            ActiveOverlay::Radial(_) => self
                .build_radial_halo_view(snapshot)
                .map(OverlayView::Radial),
            ActiveOverlay::ValueInput(_) => {
                if self.overlays.radial_with_inline_value_input().is_some() {
                    self.build_radial_halo_view(snapshot)
                        .map(OverlayView::Radial)
                } else {
                    self.value_input_view().map(OverlayView::ValueInput)
                }
            }
            ActiveOverlay::FileHub(_) => self.build_file_hub_view().map(OverlayView::FileHub),
            ActiveOverlay::PresetBrowser(_) => {
                self.preset_browser_view().map(OverlayView::PresetBrowser)
            }
            ActiveOverlay::GrooveBrowser(_) => {
                self.groove_browser_view().map(OverlayView::GrooveBrowser)
            }
            ActiveOverlay::SongProperties(_) => {
                self.song_properties_view().map(OverlayView::SongProperties)
            }
            ActiveOverlay::Palette(_) => self.palette_view().map(OverlayView::Palette),
            ActiveOverlay::Browser(_) => self.browser_view().map(OverlayView::Browser),
            ActiveOverlay::Create { .. }
            | ActiveOverlay::Workflow { .. }
            | ActiveOverlay::Authoring { .. } => self.authoring_view().map(OverlayView::Authoring),
            ActiveOverlay::Picker(_) => self.picker_view().map(OverlayView::Picker),
            ActiveOverlay::ArrangementInspect => self
                .arrangement_inspection()
                .map(OverlayView::EventInspection),
            ActiveOverlay::Settings => Some(OverlayView::Settings(self.build_settings_view())),
            ActiveOverlay::Help => Some(OverlayView::Help(self.build_help_view())),
            ActiveOverlay::Inspect | ActiveOverlay::Assets => {
                let lines = self.inspect_overlay_lines();
                let max_scroll = lines.len().saturating_sub(1);
                let allow_sample_reload = self.show_assets();
                Some(OverlayView::Inspect {
                    title: if allow_sample_reload {
                        "ASSETS · paths / readiness"
                    } else {
                        "INSPECT · definitions / references / scope"
                    },
                    lines,
                    scroll: self.help_ui.overlay_scroll.min(max_scroll),
                    allow_sample_reload,
                })
            }
            ActiveOverlay::Search { .. } => None,
        }
    }
}
