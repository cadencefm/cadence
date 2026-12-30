//! Semantic modal overlays (Capsule Radial, Browser, Authoring/Workflow drafts,
//! ValueInput, Picker, Event Provenance, Confirm, Tabbed & Searchable Help, Settings,
//! File Hub, and Inspect/Assets).
use crate::authoring::DraftView;
use crate::file_hub::ExportRow;
use crate::radial::{RadialOrigin, RadialPetalKind};
use crate::state::{ActiveOverlay, OverlayCard};
use crate::{
    App, BrowserView, EventInspectionView, GrooveBrowserView, PaletteView, PickerView,
    PresetBrowserView, SongPropertiesView, ValueInputView,
};
use cadence_core::music::note_name;
use cadence_core::params::{ParamRef, VoiceSlotParam};
use cadence_core::runtime::AudioSnapshot;
use cadence_core::wav::WavDepth;

/// Focused domain entity descriptor used by the GPU renderer to tether keyboard-summoned (`;`)
/// Capsule Radials directly to the rendered `HitTarget` of the focused entity (falling back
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
    pub bindable: bool,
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
        viewport: super::InspectionViewport,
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

#[derive(Clone, Debug)]
pub struct HelpEntry {
    pub tab: HelpTab,
    pub category: &'static str,
    pub keys: String,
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
    pub preview_tone: FileHubBadgeTone,
    pub export_summary: Option<crate::ExportSummary>,
}

impl crate::SettingsUiState {
    // The cursor, pointer hits and this projection all enumerate the same row descriptors.
    fn view(
        &self,
        preferences: &crate::preferences::Preferences,
        project: &crate::Project,
        monitor_visible: bool,
        config_path: String,
    ) -> SettingsView {
        use crate::{SettingsDirKind, SettingsRowTarget};
        let config = preferences.get();
        let preset_name = crate::layout::WorkspacePreset::from_index(config.default_preset)
            .unwrap_or(crate::layout::WorkspacePreset::Compose)
            .label();
        let default_scale_label = cadence_core::music::named_scale(&config.default_scale)
            .map(|s| cadence_core::music::scale_label(&s))
            .unwrap_or("Natural Minor")
            .to_string();
        let mut rows: Vec<_> = Self::rows(config)
            .map(|target| match target {
                SettingsRowTarget::Core(row) => {
                    let (label, value, detail) = match row {
                        crate::SettingsCoreRow::Theme => (
                            "GPU Theme",
                            config.theme.label().to_string(),
                            "Choose the editor color scheme",
                        ),
                        crate::SettingsCoreRow::FontFamily => (
                            "GPU Font",
                            config.font_family.label().to_string(),
                            "Choose the typeface for the editor",
                        ),
                        crate::SettingsCoreRow::UiScale => (
                            "UI Scale",
                            format!("{:.0}%", config.ui_scale * 100.0),
                            "Scales typography, chrome, and spacing across 85%–150%",
                        ),
                        crate::SettingsCoreRow::Preset => (
                            "Startup Layout",
                            preset_name.to_string(),
                            "Workspace layout on launch",
                        ),
                        crate::SettingsCoreRow::Monitor => (
                            "Output Monitor",
                            if monitor_visible {
                                "Visible".into()
                            } else {
                                "Hidden".into()
                            },
                            "Show the Output oscilloscope and peak meters",
                        ),
                        crate::SettingsCoreRow::TopBarMeter => (
                            "Top-Bar Stereo Meter",
                            config.top_bar_meter.label().to_string(),
                            "Compact L/R bar in the top bar (Auto hides when Output is shown)",
                        ),
                        crate::SettingsCoreRow::ArrangeLaneMeters => (
                            "Score Lane Meters",
                            if config.show_arrange_lane_meters {
                                "Visible".into()
                            } else {
                                "Hidden".into()
                            },
                            "Show left and right peak levels beside each Score lane",
                        ),
                        crate::SettingsCoreRow::Follow => (
                            "Viewport Follow",
                            config.default_follow.label().to_string(),
                            "Follow the playhead in Score and Material Rack",
                        ),
                        crate::SettingsCoreRow::AutoRecord => (
                            "Auto-Record Takes",
                            if config.auto_record_takes {
                                "On".into()
                            } else {
                                "Off".into()
                            },
                            "Arm take recording when playback starts",
                        ),
                        crate::SettingsCoreRow::DefaultBpm => (
                            "Default Tempo",
                            format!("{:.0} BPM", config.default_bpm),
                            "Starting BPM (20–300) for new blank projects",
                        ),
                        crate::SettingsCoreRow::DefaultRoot => (
                            "Default Key",
                            format!(
                                "{} (MIDI {})",
                                note_name(config.default_root_midi),
                                config.default_root_midi
                            ),
                            "Starting root note (C1–C6 / MIDI 24–84) for new projects",
                        ),
                        crate::SettingsCoreRow::DefaultScale => (
                            "Default Scale",
                            default_scale_label.clone(),
                            "Starting scale (13 named scales) for new blank projects",
                        ),
                        crate::SettingsCoreRow::LaunchQuantize => (
                            "Launch Quantize",
                            project.timing.launch.label(project),
                            "Apply changes now or at the next beat, bar or cycle",
                        ),
                        crate::SettingsCoreRow::EditTiming => (
                            "Live Edit Timing",
                            match project.timing.edits {
                                cadence_core::material::EditTiming::Now => "Now (next step)".into(),
                                cadence_core::material::EditTiming::Launch => {
                                    "Follow Launch Quantize".into()
                                }
                            },
                            "When live edits take effect during playback",
                        ),
                        crate::SettingsCoreRow::LateTolerance => (
                            "Late Tolerance",
                            format!(
                                "{} step{}",
                                project.timing.late_tolerance_steps,
                                if project.timing.late_tolerance_steps == 1 {
                                    ""
                                } else {
                                    "s"
                                }
                            ),
                            "Steps after a boundary still caught as on-time (0–4)",
                        ),
                    };
                    SettingsRowView {
                        group: row.group(),
                        label: label.into(),
                        value,
                        value_is_path: false,
                        detail: detail.into(),
                        selected: false,
                    }
                }
                SettingsRowTarget::AddDir(kind) => {
                    let (label, detail) = match kind {
                        SettingsDirKind::SampleDirs => (
                            "Sample Directories",
                            "Choose a folder to scan for audio samples",
                        ),
                        SettingsDirKind::PresetDirs => (
                            "Preset Directories",
                            "Choose a folder to scan for rack presets",
                        ),
                    };
                    let paths = kind.paths(config);
                    SettingsRowView {
                        group: target.group(),
                        label: label.into(),
                        value: if paths.is_empty() {
                            "Defaults only · Add folder".into()
                        } else {
                            format!("{} custom · Add folder", paths.len())
                        },
                        value_is_path: false,
                        detail: detail.into(),
                        selected: false,
                    }
                }
                SettingsRowTarget::DirEntry(kind, index) => SettingsRowView {
                    group: target.group(),
                    label: match kind {
                        SettingsDirKind::SampleDirs => "↪ Sample Dir",
                        SettingsDirKind::PresetDirs => "↪ Preset Dir",
                    }
                    .into(),
                    value: kind.paths(config)[index].clone(),
                    value_is_path: true,
                    detail: "Remove this folder to stop scanning it".into(),
                    selected: false,
                },
            })
            .collect();
        let cursor = self.cursor().min(rows.len().saturating_sub(1));
        if let Some(row) = rows.get_mut(cursor) {
            row.selected = true;
        }
        let editing_prompt = self.editing().map(|(kind, buf)| {
            let label = match kind {
                crate::SettingsDirKind::SampleDirs => "ADD SAMPLE DIR",
                crate::SettingsDirKind::PresetDirs => "ADD PRESET DIR",
            };
            (label.to_string(), buf.clone())
        });
        SettingsView {
            rows,
            cursor,
            scroll_offset: self.scroll_offset(),
            dirty: preferences.dirty(),
            config_path,
            editing_prompt,
        }
    }
}

impl App {
    pub(crate) fn build_help_view(&self) -> HelpView {
        self.overlays()
            .help()
            .view(self.overlays().card_scroll().unwrap_or_default())
    }

    pub(crate) fn build_settings_view(&self) -> SettingsView {
        self.overlays().settings().view(
            self.preferences(),
            self.project(),
            self.monitor_visible(),
            self.io().config_path().display().to_string(),
        )
    }

    pub(crate) fn build_file_hub_view(&self, snapshot: &AudioSnapshot) -> Option<FileHubView> {
        let hub = self.overlays().file_hub()?;
        let tabs = crate::FileHubTab::ALL
            .iter()
            .map(|&t| (t.label(), t == hub.tab))
            .collect();

        let mut preview_tone = FileHubBadgeTone::Focus;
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
                                .io()
                                .supported_import_formats()
                                .into_iter()
                                .map(|spec| spec.label)
                                .collect();
                            if formats.is_empty() {
                                "Select an Instrument preset, Groove bank, or MIDI profile"
                                    .into()
                            } else {
                                format!(
                                    "Select a {} song, Instrument preset, Groove bank, or MIDI profile",
                                    formats.join("/")
                                )
                            }
                        }
                        crate::FileHubTab::Browse => {
                            "Browse folders and projects"
                                .into()
                        }
                        _ => {
                            "Start a project or open a recent song, example or take"
                                .into()
                        }
                    });
                (rows, preview)
            }
            crate::FileHubTab::Save => {
                let save_label = if self.doc().is_untitled() {
                    format!("Save ({})", hub.save_as_path)
                } else {
                    format!(
                        "Quick Save ({}{})",
                        self.doc().save_path().display(),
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
                        detail: "Save a copy of the project as JSON".into(),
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
                        detail: "Export active or most recent take (.take.jsonl)"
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
                    5 => match self.takes().event_count() {
                        Some(changes) => format!("Saves live take ({}) as portable .take.jsonl", super::take_description(self.take_bar_count(), changes)),
                        None => "Record a live take or load a .take.jsonl file before exporting.".into(),
                    },
                    _ => format!("Active project: \"{}\" · {} bars @ {:.1} BPM · {} racks", self.doc().project().title, self.doc().project().bars.get(), self.doc().project().bpm.as_f64(), self.doc().project().racks.len()),
                };
                (rows, preview)
            }
            crate::FileHubTab::Export => {
                let bar_map = self.doc().project().bar_map();
                let scope_text = match hub.export_scope {
                    crate::ExportScopeKind::FullSong => {
                        format!("Full Song ({} bars)", self.doc().project().bars.get())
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
                                self.doc().project().bars.get()
                            )
                        }
                    },
                    crate::ExportScopeKind::CustomBars => {
                        format!("Custom ({} bars)", hub.export_custom_bars)
                    }
                    crate::ExportScopeKind::ActiveTake => {
                        if self.takes().has_material() {
                            format!(
                                "Active Take ({})",
                                super::take_length(self.take_bar_count())
                            )
                        } else {
                            "Active Take (no take recorded yet)".into()
                        }
                    }
                };
                let config = self.config();
                let format = config.export_format();
                let clips = format.clips() && super::master_clipped(snapshot);
                let master_only = hub.export_mode() == crate::ExportMode::MasterWav;
                let row = |section, badge, badge_tone, label: &str, value, detail: String| {
                    FileHubRowView {
                        section,
                        badge,
                        badge_tone,
                        label: label.into(),
                        value,
                        detail,
                        selected: false,
                        is_action: false,
                        is_dir: false,
                    }
                };
                let option = |badge, label: &str, value: String, detail: &str| {
                    let tone = FileHubBadgeTone::Routing;
                    row("RENDER FORMAT", badge, tone, label, value, detail.into())
                };
                let rows = ExportRow::listed(config.export_depth)
                    .iter()
                    .enumerate()
                    .map(|(at, line)| FileHubRowView {
                        selected: hub.cursor == at,
                        ..match line {
                            ExportRow::Mode => option(
                                "MODE",
                                "Export Mode",
                                hub.export_mode().label().into(),
                                match hub.export_scope {
                                    crate::ExportScopeKind::ActiveTake => {
                                        "Active Take renders one stereo WAV"
                                    }
                                    _ => "Master stereo WAV with optional Voice Rack stems",
                                },
                            ),
                            ExportRow::Scope => option(
                                "SCOPE",
                                "Time Range",
                                scope_text.clone(),
                                "Full song, loop, custom bar range or active take",
                            ),
                            ExportRow::Rate => {
                                let device = self.effective_audio_sample_rate(0);
                                let detail = match config.export_sample_rate == device {
                                    true => "The same as the audio device".into(),
                                    false => format!(
                                        "The audio device is set to {}",
                                        crate::format_sample_rate(device)
                                    ),
                                };
                                let rate = crate::format_sample_rate(config.export_sample_rate);
                                option("RATE", "Sample Rate", rate, &detail)
                            }
                            ExportRow::Depth => {
                                let detail = match config.export_depth {
                                    WavDepth::Pcm16 => "For CDs and players that need it. Peaks above 0 dB clip",
                                    WavDepth::Pcm24 => {
                                        "For mixing and mastering. Peaks above 0 dB clip"
                                    }
                                    WavDepth::Float32 => {
                                        "Keeps peaks above 0 dB, to turn down in another program"
                                    }
                                };
                                let depth = config.export_depth.label().into();
                                FileHubRowView {
                                    badge_tone: match clips {
                                        true => FileHubBadgeTone::Warning,
                                        false => FileHubBadgeTone::Routing,
                                    },
                                    ..option("DEPTH", "Bit Depth", depth, detail)
                                }
                            }
                            ExportRow::Dither => option(
                                "DITHER",
                                "Dither",
                                if config.export_dither { "On" } else { "Off" }.into(),
                                "A faint hiss that keeps quiet fades and tails smooth",
                            ),
                            ExportRow::Destination => FileHubRowView {
                                is_dir: !master_only,
                                ..row(
                                    "DESTINATION",
                                    if master_only { "WAV" } else { "DIR" },
                                    match master_only {
                                        true => FileHubBadgeTone::Routing,
                                        false => FileHubBadgeTone::Warning,
                                    },
                                    "Output Path",
                                    hub.export_dest().to_owned(),
                                    match master_only {
                                        true => format!("{} stereo WAV", config.export_depth.label()),
                                        false => "00-Master.wav and isolated stems for unmuted Voice Racks on unmuted buses".into(),
                                    },
                                )
                            },
                            ExportRow::Render => FileHubRowView {
                                is_action: true,
                                ..row(
                                    "DESTINATION",
                                    "RUN",
                                    FileHubBadgeTone::Playhead,
                                    match master_only {
                                        true => "▶ Render Stereo WAV Now",
                                        false => "▶ Render Master + Stems Now",
                                    },
                                    String::new(),
                                    "The same mixer and effects you hear, rendered to a file".into(),
                                )
                            },
                        }
                    })
                    .collect();
                let playable = match hub.export_scope {
                    crate::ExportScopeKind::ActiveTake => self.takes().has_material(),
                    _ => self.ready(),
                };
                if clips || !playable {
                    preview_tone = FileHubBadgeTone::Warning;
                }
                let preview = match hub.export_scope {
                    crate::ExportScopeKind::ActiveTake if !playable => {
                        "Record or open a take before rendering".to_owned()
                    }
                    _ if !playable => {
                        "Missing sample assets · choose Inspect Sample Assets & Readiness in the Action Palette".into()
                    }
                    _ if clips => format!(
                        "Master went over 0 dB while playing, and {} clips there · turn Master down or choose 32-bit float",
                        config.export_depth.label()
                    ),
                    crate::ExportScopeKind::ActiveTake => {
                        "Stereo playback of the recorded performance with two bars for effect tails"
                            .to_owned()
                    }
                    _ => format!(
                        "Ready to render \"{}\" @ {:.1} BPM",
                        self.doc().project().title,
                        self.doc().project().bpm.as_f64()
                    ),
                };
                (rows, preview)
            }
        };

        Some(FileHubView {
            tabs,
            active_tab: hub.tab,
            current_dir: hub.dir.display().to_string(),
            query: hub.query.clone(),
            searching: hub.input.searching(),
            editing_field: hub.editing_field.clone(),
            rows,
            cursor: hub.cursor,
            scroll_offset: hub.scroll_offset,
            preview,
            preview_tone,
            export_summary: self.session().last_export().cloned(),
        })
    }

    /// Supply measured cell capacity before projecting a live or pointer frame.
    pub fn set_inspection_viewport(&mut self, viewport: super::InspectionViewport) {
        if self.overlays().inspection_viewport() != viewport {
            let lines = if self.show_inspection() && self.overlays().card_scroll() != Some(0) {
                self.inspect_overlay_lines()
            } else {
                Vec::new()
            };
            self.overlays_mut()
                .set_inspection_viewport(viewport, &lines);
        }
    }

    pub(crate) fn card_last_start(&self, kind: OverlayCard) -> usize {
        match kind {
            OverlayCard::Help => self.overlays().help().entries().count().saturating_sub(1),
            OverlayCard::Inspect | OverlayCard::Assets => self
                .overlays()
                .inspection_viewport()
                .last_start(&self.inspect_overlay_lines()),
        }
    }

    pub(crate) fn inspect_overlay_lines(&self) -> Vec<String> {
        if self.show_assets() {
            return self.inspect_assets().format_lines();
        }
        let info = self.inspect(None);
        let block = info.placement.as_ref().and_then(|p| self.block(p.id));
        info.format_lines(
            self.project(),
            self.workspace().material_state().edit_scope,
            block
                .as_ref()
                .map(|b| (b, self.format_placement_starts(b.start_step(), b.home))),
        )
    }

    pub(crate) fn build_radial_halo_view(
        &self,
        snapshot: &AudioSnapshot,
    ) -> Option<RadialHaloView> {
        let (state, inline_val) = self.overlays().radial_with_inline_value_input()?;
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
                        ..
                    } => {
                        let address = &self.control_in_scope(*address);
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
                        let (base_norm, default_norm, value_label, disabled) = match self
                            .read_note_sculpt_field(self.stage_in_scope(*node_id), *step, *field)
                        {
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
                    bindable: petal.bind_target().is_some(),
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
                    srcs.get(self.source_cursor().min(srcs.len().saturating_sub(1)))
                        .copied()
                });
                Some(FocusedEntityAnchor::PatternStep {
                    step: *step,
                    voice: self.note_voice(),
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
                if self.workspace().rack_ui().tab == RackTab::Patchbay {
                    Some(FocusedEntityAnchor::RackPatchbayNode {
                        module_id: *module_id,
                    })
                } else {
                    let pill_idx = self
                        .voice_patch(*rack_id)
                        .and_then(|patch| patch.zone(*zone_id).map(|z| (patch, z)))
                        .map_or(self.workspace().rack_ui().panel_slot, |(patch, zone)| {
                            let pills = crate::rack::rack_panel_pills(patch, zone);
                            self.workspace()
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
                    .map_or(0, |patch| self.active_zone_index(*rack_id, patch));
                Some(FocusedEntityAnchor::RackZonePill(z_idx))
            }
            RadialTarget::VoiceRack { .. } => Some(FocusedEntityAnchor::RackModulePill(0)),
            RadialTarget::Effect { .. } => match scope {
                NormalScope::Mixer => Some(FocusedEntityAnchor::MixerSlot {
                    rack: self.selected_rack(),
                    slot: self.mixer_ui().slot(),
                }),
                NormalScope::DetailRackBus | NormalScope::DetailRackPanel => Some(
                    FocusedEntityAnchor::RackControlRow(self.workspace().control_cursor()),
                ),
                _ => Some(FocusedEntityAnchor::EffectControlRow(
                    self.workspace().control_cursor(),
                )),
            },
            RadialTarget::MixerRack { rack } => match scope {
                NormalScope::DetailRackBus | NormalScope::DetailRackPanel => Some(
                    FocusedEntityAnchor::RackControlRow(self.workspace().control_cursor()),
                ),
                _ => Some(FocusedEntityAnchor::MixerSlot {
                    rack: *rack,
                    slot: self.mixer_ui().slot(),
                }),
            },
            RadialTarget::Sample { slice_index, .. } => {
                Some(FocusedEntityAnchor::SampleSliceOrToolbar {
                    slice_index: *slice_index,
                    toolbar_index: self.workspace().sample().toolbar_field().index(),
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
                    .position(|n| Some(n.id) == self.selected_node())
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
                    rack: self.selected_rack(),
                    slot: self.mixer_ui().slot(),
                }),
                NormalScope::DetailRackPanel
                | NormalScope::DetailRackZones
                | NormalScope::DetailRackBus => Some(FocusedEntityAnchor::RackControlRow(
                    self.workspace().control_cursor(),
                )),
                NormalScope::DetailRackPatchbay => self
                    .workspace()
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
                    FocusedEntityAnchor::EffectControlRow(self.workspace().control_cursor()),
                ),
                NormalScope::Sample => Some(FocusedEntityAnchor::SampleSliceOrToolbar {
                    slice_index: None,
                    toolbar_index: self.workspace().sample().toolbar_field().index(),
                }),
                NormalScope::Macros => Some(FocusedEntityAnchor::MacroDial(self.macro_ui().slot())),
                NormalScope::GraphComposition => Some(FocusedEntityAnchor::GraphNode {
                    is_composition: true,
                    col: self.workspace().graph().composition().position().0,
                    row: self.workspace().graph().composition().position().1,
                }),
                _ if crate::commands::ScopeSet::PatternAll.matches(scope) => {
                    Some(FocusedEntityAnchor::PatternStep {
                        step: self.cursor(),
                        voice: self.note_voice(),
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
                crate::layout::DeckKind::Take => Some(FocusedEntityAnchor::TakeBar(
                    self.session().takes().cursor_bar,
                )),
                _ => None,
            },
            RadialTarget::Leader(_) => match scope {
                _ if crate::commands::ScopeSet::PatternAll.matches(scope) => {
                    Some(FocusedEntityAnchor::PatternStep {
                        step: self.cursor(),
                        voice: self.note_voice(),
                        source_node_id: None,
                    })
                }
                _ => None,
            },
        }
    }

    pub(super) fn build_overlay_view(&self, snapshot: &AudioSnapshot) -> Option<OverlayView> {
        match self.overlays().top()? {
            ActiveOverlay::Confirm(action) => {
                let sheet = self.confirmation(action);
                Some(OverlayView::Confirm {
                    title: sheet.title,
                    message: sheet.message,
                    confirm_label: sheet.buttons.confirm_label,
                    save_label: sheet.buttons.save_label(),
                })
            }
            ActiveOverlay::Radial(_) => self
                .build_radial_halo_view(snapshot)
                .map(OverlayView::Radial),
            ActiveOverlay::ValueInput(_) => {
                if self.overlays().radial_with_inline_value_input().is_some() {
                    self.build_radial_halo_view(snapshot)
                        .map(OverlayView::Radial)
                } else {
                    self.value_input_view().map(OverlayView::ValueInput)
                }
            }
            ActiveOverlay::FileHub(_) => {
                self.build_file_hub_view(snapshot).map(OverlayView::FileHub)
            }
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
            ActiveOverlay::Properties(_) => self.authoring_view().map(OverlayView::Authoring),
            ActiveOverlay::Picker(_) => self.picker_view().map(OverlayView::Picker),
            ActiveOverlay::ArrangementInspect => self
                .arrangement_inspection()
                .map(OverlayView::EventInspection),
            ActiveOverlay::Settings => Some(OverlayView::Settings(self.build_settings_view())),
            ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            } => Some(OverlayView::Help(self.build_help_view())),
            ActiveOverlay::Card {
                kind: OverlayCard::Inspect | OverlayCard::Assets,
                scroll,
            } => {
                let allow_sample_reload = self.show_assets();
                Some(OverlayView::Inspect {
                    title: if allow_sample_reload {
                        "ASSETS · paths / readiness"
                    } else {
                        "INSPECT · definitions / references / scope"
                    },
                    lines: self.inspect_overlay_lines(),
                    scroll: *scroll,
                    viewport: self.overlays().inspection_viewport(),
                    allow_sample_reload,
                })
            }
            ActiveOverlay::Search { .. } => None,
        }
    }
}
