//! File Hub targets, listing state, save destinations and export choices.
mod actions;
mod browse;
mod dialog;
pub(crate) use dialog::{ChosenFile, MidiProfileFile, ProjectFile, RackPresetFile, TakeFile};
pub(in crate::controller) use dialog::{DialogContext, DialogOutcome, DialogTarget};
pub use dialog::{FileDialogKind, FileDialogRequest};
pub(crate) mod export;

use crate::preview_browser::{FilterCommand, FilterInput, FilterListKeyOutcome};
use crate::*;
use std::collections::HashMap;

/// Authoritative header action button descriptor shared by File Hub view projection
/// and pointer `ActivateButton(index)` dispatch.
pub(in crate::controller) struct FileHubAction {
    pub label: &'static str,
    pub compact_label: &'static str,
    pub shortcut: fn() -> String,
    pub op: fn() -> Operation,
}

pub(in crate::controller) const FILE_HUB_ACTIONS: &[FileHubAction] = &[FileHubAction {
    label: "Native Finder",
    compact_label: "Finder",
    shortcut: crate::commands::browser::system_dialog_hint,
    op: || Operation::Dialog,
}];

pub(in crate::controller) fn action_at(index: usize) -> Option<Operation> {
    FILE_HUB_ACTIONS.get(index).map(|action| (action.op)())
}

pub(crate) fn action_views() -> Vec<crate::view::OverlayButtonView> {
    FILE_HUB_ACTIONS
        .iter()
        .map(|action| crate::view::OverlayButtonView {
            label: action.label.into(),
            compact_label: Some(action.compact_label),
            shortcut: (action.shortcut)(),
            tone: crate::view::OverlayButtonTone::Accent,
            emphasized: true,
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileHubTab {
    #[default]
    Quick,
    Browse,
    Save,
    Import,
    Export,
}

impl FileHubTab {
    pub const ALL: [Self; 5] = [
        Self::Quick,
        Self::Browse,
        Self::Save,
        Self::Import,
        Self::Export,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Quick => "Quick Open",
            Self::Browse => "Browse",
            Self::Save => "Save & Bundle",
            Self::Import => "Import",
            Self::Export => "Export Audio",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Quick => 0,
            Self::Browse => 1,
            Self::Save => 2,
            Self::Import => 3,
            Self::Export => 4,
        }
    }

    pub fn cycle(self, dir: isize) -> Self {
        let idx = self.index() as isize;
        let len = Self::ALL.len() as isize;
        Self::ALL[(idx + dir).rem_euclid(len) as usize]
    }

    /// True for list/filterable tabs (`Quick`, `Browse`, `Import`) as opposed to form tabs (`Save`, `Export`).
    pub fn is_list_tab(self) -> bool {
        matches!(self, Self::Quick | Self::Browse | Self::Import)
    }

    /// True for tabs that browse `hub.dir` directly (`Browse`, `Import`).
    pub fn has_dir_browser(self) -> bool {
        matches!(self, Self::Browse | Self::Import)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportMode {
    #[default]
    MasterWav,
    MasterAndStems,
}

impl ExportMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::MasterWav => "Master Stereo WAV",
            Self::MasterAndStems => "Master + Voice Rack Stems",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::MasterWav => Self::MasterAndStems,
            Self::MasterAndStems => Self::MasterWav,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportScopeKind {
    #[default]
    FullSong,
    LoopRegion,
    CustomBars,
    ActiveTake,
}

impl ExportScopeKind {
    fn mode(self, arrangement_mode: ExportMode) -> ExportMode {
        match self {
            Self::ActiveTake => ExportMode::MasterWav,
            Self::FullSong | Self::LoopRegion | Self::CustomBars => arrangement_mode,
        }
    }

    pub const ALL: [Self; 4] = [
        Self::FullSong,
        Self::LoopRegion,
        Self::CustomBars,
        Self::ActiveTake,
    ];

    pub fn cycle(self, dir: isize) -> Self {
        let idx = Self::ALL.iter().position(|&k| k == self).unwrap_or(0) as isize;
        let len = Self::ALL.len() as isize;
        Self::ALL[(idx + dir).rem_euclid(len) as usize]
    }
}

/// Post-export telemetry surfaced inside the File Hub's Export Audio tab.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportSummary {
    pub target: String,
    pub files_written: usize,
    pub duration_sec: f64,
    pub peak_left_db: f64,
    pub peak_right_db: f64,
    pub rms_db: f64,
    pub clips: u64,
    pub sample_rate: u32,
}

impl std::fmt::Display for ExportSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Exported {} ({} file{}, {:.1}s · peak {:+.1}/{:+.1} dBFS · {} clips)",
            self.target,
            self.files_written,
            if self.files_written == 1 { "" } else { "s" },
            self.duration_sec,
            self.peak_left_db,
            self.peak_right_db,
            self.clips
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileEntryKind {
    NewProject,
    ParentDir,
    Dir,
    Bundle,
    Project,
    Example,
    Take,
    ExternalImport(&'static str),
    RackPreset,
    FilterGrooveBank,
    MidiProfile,
    Json,
}

impl FileEntryKind {
    pub fn badge(self) -> &'static str {
        match self {
            Self::NewProject => "NEW",
            Self::ParentDir | Self::Dir => "DIR",
            Self::Bundle => "BUNDLE",
            Self::Project => "PROJ",
            Self::Example => "DEMO",
            Self::Take => "TAKE",
            Self::ExternalImport(badge) => badge,
            Self::RackPreset => "PRESET",
            Self::FilterGrooveBank => "GROOVE",
            Self::MidiProfile => "MIDI",
            Self::Json => "JSON",
        }
    }
}

#[derive(Clone, Debug)]
pub struct FileHubEntry {
    pub section: &'static str,
    pub kind: FileEntryKind,
    pub label: String,
    pub detail: String,
    pub path: PathBuf,
    pub preset_id: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct FileHubState {
    pub(crate) formats: Vec<&'static str>,
    after_save: Option<crate::confirmation::AfterProjectSave>,
    pub tab: FileHubTab,
    pub dir: PathBuf,
    pub entries: Vec<FileHubEntry>,
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub query: String,
    pub input: FilterInput,
    pub editing_field: Option<String>,
    pub editing_export: bool,
    save_as_path: String,
    bundle_dir: String,
    preset_path: String,
    midi_profile_path: String,
    take_path: String,
    arrangement_mode: ExportMode,
    pub export_scope: ExportScopeKind,
    pub export_custom_bars: u32,
    pub export_sample_rate: u32,
    master_wav: String,
    stems_dir: String,
    take_wav: String,
    json_index: browse::JsonIndex,
    pub preview_cache: HashMap<PathBuf, String>,
}

/// File Hub display, inline edits, row actions and native choosers share this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SaveRow {
    Project,
    ProjectAs,
    Bundle,
    Preset,
    MidiProfile,
    Take,
}

impl SaveRow {
    pub(crate) const ALL: [Self; 6] = [
        Self::Project,
        Self::ProjectAs,
        Self::Bundle,
        Self::Preset,
        Self::MidiProfile,
        Self::Take,
    ];
}

/// File Hub Export display, inline edits, and row activation share this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExportRow {
    Mode,
    Scope,
    SampleRate,
    OutputPath,
    RenderNow,
}

impl ExportRow {
    pub(crate) const ALL: [Self; 5] = [
        Self::Mode,
        Self::Scope,
        Self::SampleRate,
        Self::OutputPath,
        Self::RenderNow,
    ];
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HubRow {
    Command,
    Preview,
}

impl FileHubState {
    pub(crate) fn select_row(&mut self, row: usize, preview: Option<String>) -> Option<HubRow> {
        if row >= self.row_count() {
            return None;
        }
        if self.cursor != row {
            self.editing_field = None;
        }
        self.input.finish_search();
        self.cursor = row;
        self.cache_preview(preview);
        Some(
            if self.tab.is_list_tab() && self.entries.get(row)?.kind != FileEntryKind::NewProject {
                HubRow::Preview
            } else {
                HubRow::Command
            },
        )
    }

    fn cache_preview(&mut self, preview: Option<String>) {
        if let Some((entry, preview)) = self.entries.get(self.cursor).zip(preview) {
            self.preview_cache
                .entry(entry.path.clone())
                .or_insert(preview);
        }
    }

    pub(crate) fn take_after_save(&mut self) -> Option<crate::confirmation::AfterProjectSave> {
        self.after_save.take()
    }

    pub(crate) fn save_row(&self) -> Option<SaveRow> {
        if self.tab != FileHubTab::Save {
            return None;
        }
        SaveRow::ALL.get(self.cursor).copied()
    }

    pub(crate) fn export_row(&self) -> Option<ExportRow> {
        if self.tab != FileHubTab::Export {
            return None;
        }
        ExportRow::ALL.get(self.cursor).copied()
    }

    pub(crate) fn focus_save_row(&mut self, row: SaveRow) {
        if let Some(index) = SaveRow::ALL.iter().position(|&candidate| candidate == row) {
            self.cursor = index;
        }
    }

    pub(crate) fn path_for<'a>(&'a self, row: SaveRow, document: &'a Document) -> &'a Path {
        match row {
            SaveRow::Project => document
                .current_save_path()
                .unwrap_or_else(|| Path::new(&self.save_as_path)),
            SaveRow::ProjectAs => Path::new(&self.save_as_path),
            SaveRow::Bundle => Path::new(&self.bundle_dir),
            SaveRow::Preset => Path::new(&self.preset_path),
            SaveRow::MidiProfile => Path::new(&self.midi_profile_path),
            SaveRow::Take => Path::new(&self.take_path),
        }
    }

    fn set_save_path(&mut self, path: String) {
        self.editing_field = None;
        match self.save_row() {
            Some(SaveRow::ProjectAs) => self.save_as_path = path,
            Some(SaveRow::Bundle) => self.bundle_dir = path,
            Some(SaveRow::Preset) => self.preset_path = path,
            Some(SaveRow::MidiProfile) => self.midi_profile_path = path,
            Some(SaveRow::Take) => self.take_path = path,
            Some(SaveRow::Project) | None => {}
        }
    }

    pub(crate) fn row_count(&self) -> usize {
        match self.tab {
            FileHubTab::Quick | FileHubTab::Browse | FileHubTab::Import => self.entries.len(),
            FileHubTab::Save => SaveRow::ALL.len(),
            FileHubTab::Export => ExportRow::ALL.len(),
        }
    }

    pub(crate) fn export_mode(&self) -> ExportMode {
        self.export_scope.mode(self.arrangement_mode)
    }

    fn toggle_export_mode(&mut self) {
        if self.export_scope != ExportScopeKind::ActiveTake {
            self.arrangement_mode = self.arrangement_mode.toggle();
        }
    }

    pub(crate) fn export_dest(&self) -> &str {
        match self.export_scope {
            ExportScopeKind::ActiveTake => &self.take_wav,
            _ => match self.arrangement_mode {
                ExportMode::MasterWav => &self.master_wav,
                ExportMode::MasterAndStems => &self.stems_dir,
            },
        }
    }

    fn set_export_dest(&mut self, path: String) {
        self.editing_field = None;
        match self.export_scope {
            ExportScopeKind::ActiveTake => self.take_wav = path,
            _ => match self.arrangement_mode {
                ExportMode::MasterWav => self.master_wav = path,
                ExportMode::MasterAndStems => self.stems_dir = path,
            },
        }
    }

    pub(crate) fn cycle_export_sample_rate(&mut self, dir: isize) {
        let idx = SAMPLE_RATES
            .iter()
            .position(|&sr| sr == self.export_sample_rate)
            .unwrap_or(1) as isize;
        self.export_sample_rate =
            SAMPLE_RATES[(idx + dir).rem_euclid(SAMPLE_RATES.len() as isize) as usize];
    }
}

const DEFAULT_SAMPLE_RATE: u32 = 48_000;
pub(crate) const SAMPLE_RATES: [u32; 3] = [44_100, DEFAULT_SAMPLE_RATE, 96_000];

pub(crate) fn slugify(title: &str) -> String {
    crate::slugify(title, "cadence-song", None)
}

/// Initial location and focus in the File Hub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileHubTarget {
    Tab(FileHubTab),
    LoadTake,
    LoadGrooveBank,
    LoadMidiProfile,
    SaveTake,
    SaveMidiProfile,
    SavePreset,
}

/// Read-only sources for directory navigation and bounded file previews.
pub(in crate::controller) struct Listing<'a> {
    pub(in crate::controller) io: &'a dyn FileLookup,
    pub(in crate::controller) doc: &'a Document,
    pub(in crate::controller) config: &'a cadence_core::config::UserConfig,
    pub(in crate::controller) assets: &'a AssetCatalogs,
}

pub(in crate::controller) struct Defaults<'a> {
    pub(in crate::controller) listing: Listing<'a>,
    pub(in crate::controller) rack: Option<Id>,
    pub(in crate::controller) profile: String,
}

pub(in crate::controller) enum Navigation {
    Select {
        row: usize,
        activate: bool,
        click: bool,
    },
    Tab(FileHubTab),
    Filter(String),
    Parent,
    Home,
    Folder(PathBuf),
    Reload,
}

pub(in crate::controller) enum Operation {
    Import(PathBuf),
    PresetId(String),
    Project(PathBuf),
    SaveProject(PathBuf),
    ChosenProject(ChosenFile<ProjectFile>),
    SaveTake(crate::perform::TakeDestination),
    SaveAsset(crate::controller::dispatch::AssetSave),
    Export(export::Export),
    Dialog,
}

/// Narrow outcome of File Hub keyboard and navigation interactions.
pub(in crate::controller) enum Outcome {
    Done,
    Dismiss,
    Message(String),
    PlayOrStopPreview,
    Navigate(Navigation),
    File(Operation),
    NewProject,
    SaveBundle(PathBuf),
    LoadTake(PathBuf),
}

impl FileHubTarget {
    pub(in crate::controller) fn prepare(self, defaults: &Defaults<'_>) -> (FileHubState, String) {
        use FileHubTab::{Import, Quick};
        let (tab, kind, status) = match self {
            Self::Tab(tab) => {
                return (
                    FileHubState::new(defaults, tab),
                    format!("File Hub · {}", tab.label()),
                )
            }
            Self::LoadTake => (
                Quick,
                FileEntryKind::Take,
                "File Hub · Choose a take to load",
            ),
            Self::LoadGrooveBank => (
                Import,
                FileEntryKind::FilterGrooveBank,
                "File Hub · Choose a filter groove bank (.json)",
            ),
            Self::LoadMidiProfile => (
                Import,
                FileEntryKind::MidiProfile,
                "File Hub · Choose a MIDI profile (.midi.json)",
            ),
            Self::SaveTake => {
                return FileHubState::save(
                    defaults,
                    SaveRow::Take,
                    "Save Take As · choose a destination",
                )
            }
            Self::SavePreset => {
                return FileHubState::save(
                    defaults,
                    SaveRow::Preset,
                    "Save Rack Preset · choose a destination",
                )
            }
            Self::SaveMidiProfile => {
                return FileHubState::save(
                    defaults,
                    SaveRow::MidiProfile,
                    "Save MIDI Profile · choose a destination",
                )
            }
        };
        let mut hub = FileHubState::new(defaults, tab);
        if let Some(index) = hub.entries.iter().position(|e| e.kind == kind) {
            hub.cursor = index;
            defaults.listing.warm_file_hub_preview(&mut hub);
        }
        (hub, status.into())
    }
}

impl FileHubState {
    pub(in crate::controller) fn project_save(
        defaults: &Defaults<'_>,
        action: crate::confirmation::AfterProjectSave,
    ) -> Self {
        let mut hub = Self::new(defaults, FileHubTab::Save);
        hub.after_save = Some(action);
        hub
    }

    fn save(defaults: &Defaults<'_>, row: SaveRow, status: &str) -> (Self, String) {
        let mut hub = Self::new(defaults, FileHubTab::Save);
        hub.focus_save_row(row);
        if row == SaveRow::Take {
            hub.take_path = crate::perform::TakeDestination::suggested_path(
                defaults.listing.doc,
                defaults.listing.io,
            )
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        }
        (hub, status.into())
    }

    fn new(defaults: &Defaults<'_>, tab: FileHubTab) -> Self {
        let slug = slugify(&defaults.listing.doc.project().title);
        let dir = defaults.listing.doc.asset_base().clone();
        let save_as_path = defaults
            .listing
            .doc
            .suggested_save_path()
            .display()
            .to_string();
        let bundle_dir = dir.join(format!("{slug}-bundle")).display().to_string();
        let preset_name = defaults
            .rack
            .and_then(|id| defaults.listing.doc.project().rack(id))
            .map_or("rack", |rack| rack.name.as_str());
        let preset_path =
            crate::controller::dispatch::playback::assets::publication::preset_destination(
                &dir,
                preset_name,
            )
            .display()
            .to_string();
        let midi_profile_path = defaults
            .listing
            .config
            .midi_profile_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| {
                dir.join(format!("{}.midi.json", defaults.profile))
                    .display()
                    .to_string()
            });
        let take_path = dir
            .join("takes")
            .join(format!("{slug}.take.jsonl"))
            .display()
            .to_string();
        let output = |name: String| dir.join(name).display().to_string();
        let master_wav = output(format!("{slug}.wav"));
        let stems_dir = output(format!("{slug}-stems"));
        let take_wav = output(format!("{slug}-take.wav"));
        let export_custom_bars = defaults.listing.doc.project().bars.get() as u32;

        let mut state = Self {
            formats: defaults
                .listing
                .io
                .supported_import_formats()
                .into_iter()
                .map(|format| format.label)
                .collect(),
            after_save: None,
            tab,
            dir,
            entries: Vec::new(),
            cursor: 0,
            scroll_offset: None,
            query: String::new(),
            input: FilterInput::default(),
            editing_field: None,
            editing_export: false,
            save_as_path,
            bundle_dir,
            preset_path,
            midi_profile_path,
            take_path,
            arrangement_mode: ExportMode::MasterWav,
            export_scope: ExportScopeKind::FullSong,
            export_custom_bars,
            export_sample_rate: DEFAULT_SAMPLE_RATE,
            master_wav,
            stems_dir,
            take_wav,
            json_index: Default::default(),
            preview_cache: HashMap::new(),
        };
        state.populate(&defaults.listing);
        state
    }

    fn populate(&mut self, source: &Listing<'_>) {
        self.cursor = 0;
        source.refresh_file_hub_entries(self);
        if self.tab == FileHubTab::Browse {
            self.cursor = browse::first_dir_entry_cursor(&self.entries);
            source.warm_file_hub_preview(self);
        }
    }
}

impl FileHubState {
    pub(in crate::controller::editor) fn handle_key(
        &mut self,
        doc: &Document,
        key: KeyEvent,
    ) -> Result<Outcome> {
        let hub = self;
        if key.code == commands::browser::SYSTEM_DIALOG
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && !hub.input.searching()
            && hub.editing_field.is_none()
            && !hub.editing_export
        {
            return Ok(if key.kind == KeyEventKind::Repeat {
                Outcome::Done
            } else {
                Outcome::File(Operation::Dialog)
            });
        }

        const PAGE: usize = 8;
        if let Some(buf) = hub.editing_field.as_mut() {
            match key.code {
                commands::dialog::CANCEL => hub.editing_field = None,
                commands::dialog::ACCEPT => {
                    let path = std::mem::take(buf);
                    hub.editing_field = None;
                    match hub.tab {
                        FileHubTab::Save => hub.set_save_path(path),
                        FileHubTab::Export => hub.set_export_dest(path),
                        _ => return Ok(Outcome::Done),
                    }
                    return Ok(Outcome::Message(
                        "Path updated · confirm to continue".into(),
                    ));
                }
                KeyCode::Backspace => {
                    buf.pop();
                }
                commands::CLEAR_TEXT if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    buf.clear()
                }
                KeyCode::Char(c)
                    if !c.is_control()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && buf.len() < 512 =>
                {
                    buf.push(c)
                }
                _ => {}
            }
            return Ok(Outcome::Done);
        }
        if hub.tab.is_list_tab() {
            match hub
                .input
                .command(key, &hub.query, hub.cursor, || hub.entries.len(), PAGE, 64)
            {
                FilterCommand::Query(query) => {
                    return Ok(Outcome::Navigate(Navigation::Filter(query)))
                }
                FilterCommand::Select(row) => {
                    return Ok(Outcome::Navigate(Navigation::Select {
                        row,
                        click: false,
                        activate: false,
                    }))
                }
                FilterCommand::Action(
                    FilterListKeyOutcome::Ignored | FilterListKeyOutcome::SearchStarted,
                ) => return Ok(Outcome::Done),
                FilterCommand::Action(_) => {}
            }
        }

        // Reject unhandled Ctrl/Alt chords before Export edit mode and tab-switching keys.
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return Ok(Outcome::Done);
        }

        if key.code == commands::browser::PLAY && key.kind != KeyEventKind::Repeat {
            return Ok(Outcome::PlayOrStopPreview);
        }
        if hub.tab == FileHubTab::Export && hub.editing_export {
            if key.code == commands::dialog::CANCEL {
                hub.editing_export = false;
                return Ok(Outcome::Message("File Hub · Export browse".into()));
            }
            return hub.export_key(key);
        }
        let last = hub.row_count().saturating_sub(1);
        let jump = match key.code {
            commands::dialog::CANCEL => return Ok(Outcome::Dismiss),
            KeyCode::Char('0') => Some(0),
            KeyCode::Char('$' | 'G') | KeyCode::End => Some(last),
            KeyCode::PageUp => Some(hub.cursor.saturating_sub(PAGE)),
            KeyCode::PageDown => Some((hub.cursor + PAGE).min(last)),
            _ => None,
        };
        if let Some(row) = jump {
            return Ok(Outcome::Navigate(Navigation::Select {
                row,
                activate: false,
                click: false,
            }));
        }
        let tab = match key.code {
            commands::dialog::ADVANCE => Some(hub.tab.cycle(1)),
            commands::dialog::BACK => Some(hub.tab.cycle(-1)),
            KeyCode::Char(c @ '1'..='9') => {
                FileHubTab::ALL.get(usize::from(c as u8 - b'1')).copied()
            }
            _ => None,
        };
        if let Some(tab) = tab {
            return Ok(Outcome::Navigate(Navigation::Tab(tab)));
        }
        match hub.tab {
            FileHubTab::Quick | FileHubTab::Import | FileHubTab::Browse => hub.browse_key(doc, key),
            FileHubTab::Save => hub.save_key(doc, key),
            FileHubTab::Export => hub.export_key(key),
        }
    }
}
impl OverlayStack {
    pub(in crate::controller) fn navigate_files(
        &mut self,
        source: &Listing<'_>,
        change: Navigation,
    ) -> Result<Outcome> {
        let preview = match &change {
            Navigation::Select { row, .. } => self
                .file_hub()
                .and_then(|hub| source.file_row_preview(hub, *row)),
            _ => None,
        };
        if let Navigation::Select {
            row,
            activate,
            click,
        } = change
        {
            let Some(kind) = self.select_file_hub_row(row, preview) else {
                return Ok(Outcome::Done);
            };
            if activate || (click && kind == HubRow::Command) {
                return self
                    .file_hub_mut()
                    .context("File Hub closed")?
                    .activate(source.doc);
            }
            return Ok(Outcome::Done);
        }
        let hub = self.file_hub_mut().context("File Hub closed")?;
        let status = match change {
            Navigation::Select { .. } => return Ok(Outcome::Done),
            Navigation::Tab(tab) => {
                hub.invalidate_listing();
                hub.tab = tab;
                hub.query.clear();
                hub.input.finish_search();
                hub.editing_export = false;
                hub.populate(source);
                format!("File Hub · {}", tab.label())
            }
            Navigation::Filter(query) => {
                hub.query = query;
                source.refresh_file_hub_entries(hub);
                hub.cursor = if hub.query.is_empty() && hub.tab == FileHubTab::Browse {
                    browse::first_dir_entry_cursor(&hub.entries)
                } else {
                    0
                };
                source.warm_file_hub_preview(hub);
                return Ok(Outcome::Done);
            }
            Navigation::Parent => {
                source.navigate_file_hub_parent(hub);
                return Ok(Outcome::Done);
            }
            Navigation::Folder(dir) => {
                if hub.tab == FileHubTab::Quick {
                    hub.tab = FileHubTab::Browse;
                }
                source.navigate_file_hub_dir(hub, dir);
                return Ok(Outcome::Done);
            }
            Navigation::Home => {
                let Some(home) = source.io.home_dir().filter(|p| source.io.is_dir(p)) else {
                    return Ok(Outcome::Message("Home directory unavailable".into()));
                };
                let label = format!("Browsing home · {}", home.display());
                source.navigate_file_hub_dir(hub, home);
                label
            }
            Navigation::Reload => {
                hub.invalidate_listing();
                source.refresh_file_hub_entries(hub);
                return Ok(Outcome::Done);
            }
        };
        Ok(Outcome::Message(status))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Project;

    #[test]
    fn save_cursor_survives_confirmation_and_belongs_to_its_own_hub() {
        let mut app = App::new_in_memory(Project::demo(), "dispatch.json".into()).unwrap();
        app.studio(StudioCommand::FileHub(FileHubTarget::SavePreset))
            .unwrap();
        let original = app.overlay_stamp().unwrap();
        app.author(crate::ScoreEdit::SetTitle {
            title: "Draft".into(),
        })
        .unwrap();
        app.studio(StudioCommand::NewProject).unwrap();
        assert!(app.bindings().confirming());
        app.session(crate::SessionOp::Confirm(ConfirmVerb::Cancel))
            .unwrap();
        assert_eq!(
            app.editor()
                .overlays()
                .file_hub()
                .and_then(FileHubState::save_row),
            Some(SaveRow::Preset)
        );
        app.studio(StudioCommand::FileHub(FileHubTarget::Tab(FileHubTab::Save)))
            .unwrap();
        app.pointer_overlay(original.respond(pointer::SheetOp::SelectRow(3)))
            .unwrap();
        assert_eq!(
            app.editor()
                .overlays()
                .file_hub()
                .and_then(FileHubState::save_row),
            Some(SaveRow::Project)
        );
    }

    #[test]
    fn numeric_tab_shortcuts_refresh_status_and_leave_active_filter_text_intact() {
        let mut app = App::new_in_memory(Project::demo(), "demo.json".into()).unwrap();
        app.studio(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
            FileHubTab::Quick,
        )))
        .unwrap();
        for (i, tab) in FileHubTab::ALL.into_iter().enumerate() {
            app.press_key(&(i + 1).to_string()).unwrap();
            assert_eq!(app.editor().overlays().file_hub().unwrap().tab, tab);
            assert!(app.status().contains(tab.label()));
        }
        app.press_keys(["1", "/", "3"]).unwrap();
        let hub = app.editor().overlays().file_hub().unwrap();
        assert_eq!(hub.tab, FileHubTab::Quick);
        assert_eq!(hub.query, "3");
    }

    #[test]
    fn active_take_uses_a_separate_wav_destination_and_preserves_the_stem_directory() {
        let mut app = App::new_in_memory(Project::demo(), "/virtual/song.json".into()).unwrap();
        app.live(crate::LiveOp::set_take_armed(true)).unwrap();
        app.live(crate::LiveOp::Play { playing: true }).unwrap();
        app.live(crate::LiveOp::Advance { steps: 12 }).unwrap();
        app.live(crate::LiveOp::Stop).unwrap();
        app.studio(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
            FileHubTab::Export,
        )))
        .unwrap();
        app.press_keys(["e", "Right"]).unwrap();
        let stems = app
            .projection(&Default::default())
            .build_file_hub_view()
            .unwrap();
        assert!(stems.rows[3].is_dir);
        assert!(stems.rows[3].value.ends_with("-stems"));
        app.press_key("Esc").unwrap();
        let stems_request = app.press_key("F").unwrap().file_dialog.unwrap();
        assert_eq!(stems_request.description(), &FileDialogKind::ExportStemsDir);
        app.press_keys(["e", "Down", "Left", "Up", "Right", "Esc"])
            .unwrap();
        let take = app
            .projection(&Default::default())
            .build_file_hub_view()
            .unwrap();
        assert_eq!(take.rows[0].value, ExportMode::MasterWav.label());
        assert!(take.rows[1].value.contains("Active Take"));
        assert!(!take.rows[3].is_dir);
        assert!(take.rows[3].value.ends_with("-take.wav"));
        assert!(take.rows[4].label.contains("Stereo WAV"));
        let dialog = app
            .key(KeyEvent::new(KeyCode::Char('F'), KeyModifiers::SHIFT))
            .unwrap()
            .file_dialog;
        assert!(
            matches!(dialog.as_ref().unwrap().description(), FileDialogKind::ExportWav{default_name} if default_name.ends_with("-take.wav"))
        );
        assert!(app
            .session(stems_request.complete(Some("/virtual/export".into())))
            .is_err());
        assert!(app
            .build_export_request(
                "/virtual/export".into(),
                ExportMode::MasterAndStems,
                ExportScopeKind::ActiveTake,
                1,
                48_000,
            )
            .is_err());
        app.press_keys(["End"]).unwrap();
        let export = app
            .key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap()
            .export
            .unwrap();
        assert!(matches!(
            export.source(&app).unwrap(),
            ExportSource::ActiveTake { .. }
        ));
        assert_eq!(export.path(), Path::new(&take.rows[3].value));
        app.press_keys(["0", "Down", "e", "Right"]).unwrap();
        let restored = app
            .projection(&Default::default())
            .build_file_hub_view()
            .unwrap();
        assert_eq!(restored.rows[0].value, stems.rows[0].value);
        assert_eq!(restored.rows[3].value, stems.rows[3].value);
    }

    #[test]
    fn file_hub_tabs_stems_export_and_native_dialog_handoff_work() {
        let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
        let proj_path = PathBuf::from("/virtual/studio/demo.json");
        let mut app = App::new_with_host_io(
            Project::demo(),
            proj_path,
            Arc::clone(&io) as Arc<dyn HostIo>,
        )
        .unwrap();

        // 1. `Ctrl+f` opens File Hub on Quick Open tab; `F` emits native OpenProject dialog request!
        app.press_keys(["Ctrl+f"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "FILES");
        assert_eq!(
            app.editor().overlays().file_hub().unwrap().tab,
            FileHubTab::Quick
        );
        let dlg_out = app
            .key(KeyEvent::new(KeyCode::Char('F'), KeyModifiers::SHIFT))
            .unwrap();
        assert_eq!(
            dlg_out.file_dialog.unwrap().description(),
            &FileDialogKind::OpenProject
        );

        // 2. Switch to Export Audio tab with `5`, enter Export edit mode (`e`), toggle Master+Stems, cycle rate to 96k, render!
        app.press_keys(["5"]).unwrap();
        assert_eq!(
            app.editor().overlays().file_hub().unwrap().tab,
            FileHubTab::Export
        );
        app.press_keys(["e", "Right"]).unwrap(); // Enter Export edit mode and toggle Master+Stems on row 0
        assert_eq!(
            app.editor().overlays().file_hub().unwrap().export_mode(),
            ExportMode::MasterAndStems
        );
        app.press_keys(["Down", "Down"]).unwrap(); // Move to Sample Rate (row 2) while staying in edit mode
        app.press_keys(["Right"]).unwrap(); // 48_000 -> 96_000
        assert_eq!(
            app.editor()
                .overlays()
                .file_hub()
                .unwrap()
                .export_sample_rate,
            96_000
        );
        app.press_keys(["Down", "Down"]).unwrap(); // Move to Render Now (row 4)
        let exp_out = app
            .key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        let req = exp_out.export.expect("expected ExportRequest");
        assert!(matches!(
            req.source(&app).unwrap(),
            ExportSource::Arrangement {
                mode: ExportMode::MasterAndStems,
                ..
            }
        ));
        assert_eq!(req.sample_rate(), 96_000);

        // 3. Action::SaveBundle creates portable bundle directory + records recent project!
        let bundle_dir = PathBuf::from("/virtual/studio/export-bundle");
        app.session(crate::SessionOp::SaveBundle {
            dir: bundle_dir.clone(),
        })
        .unwrap();
        assert!(io.saved_document(bundle_dir.join("project.json")).is_some());
        assert!(!app.config().recent_projects.is_empty());

        // 4. Native Finder SaveProjectAs callback saves project and closes modal!
        let save_target = PathBuf::from("/virtual/studio/saved-via-finder.json");
        app.studio(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
            FileHubTab::Save,
        )))
        .unwrap();
        let request = app.press_key("F").unwrap().file_dialog.unwrap();
        app.session(request.complete(Some(save_target.clone())))
            .unwrap();
        assert!(io.saved_document(&save_target).is_some());
        assert_eq!(app.bindings().mode_name(), "STUDIO");
    }

    #[test]
    fn file_hub_save_preset_defaults_to_presets_subdir_creates_dir_and_appears_in_preset_browser() {
        let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
        let proj_path = PathBuf::from("/virtual/studio/demo.json");
        let presets_dir = PathBuf::from("/virtual/studio/presets");
        assert!(
            !io.is_dir(&presets_dir),
            "presets/ subdir should not pre-exist before saving"
        );

        let mut app = App::new_with_host_io(
            Project::demo(),
            proj_path,
            Arc::clone(&io) as Arc<dyn HostIo>,
        )
        .unwrap();
        let rack = app
            .document()
            .project()
            .racks
            .first()
            .expect("demo rack")
            .clone();
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack.id)))
            .unwrap();

        // `Ctrl+Shift+s` opens File Hub Save tab; `Down` × 3 focuses row 3 (Save Active Rack Preset).
        app.press_keys(["Ctrl+Shift+S", "Down", "Down", "Down"])
            .unwrap();
        let expected_path = app
            .document()
            .asset_base()
            .join("presets")
            .join(format!("{}.preset.json", slugify(&rack.name)));
        {
            let hub = app
                .editor()
                .overlays()
                .file_hub()
                .expect("FileHub state active");
            assert_eq!(hub.tab, FileHubTab::Save);
            assert_eq!(hub.cursor, 3);
            assert_eq!(PathBuf::from(&hub.preset_path), expected_path);
        }

        // Saving a preset refreshes the project catalog.
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert!(
            io.is_dir(&presets_dir),
            "save_active_rack_preset must create missing presets/ parent directory"
        );
        assert!(
            io.saved_preset(&expected_path).is_some(),
            "preset must be written to {}",
            expected_path.display()
        );

        // Close File Hub and open Preset Browser (`Q -> F -> E`): the newly saved preset is immediately discoverable.
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();
        app.press_keys(["q", "f", "e"]).unwrap();
        let pb = app
            .projection(&Default::default())
            .preset_browser()
            .expect("PresetBrowserView must open via Module Radial");
        assert!(
            pb.items.iter().any(|item| item.name == rack.name),
            "newly saved preset '{}' must immediately appear in Preset Browser; got {:?}",
            rack.name,
            pb.items.iter().map(|i| &i.name).collect::<Vec<_>>()
        );
    }

    #[test]
    fn corrupt_preset_and_midi_while_dirty_keep_file_hub_open_without_confirm() {
        let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
        let proj_path = PathBuf::from("/virtual/studio/demo.json");
        let corrupt_preset = PathBuf::from("/virtual/studio/broken.preset.json");
        let corrupt_midi = PathBuf::from("/virtual/studio/broken.midi.json");
        let corrupt_generic = PathBuf::from("/virtual/studio/broken.json");
        io.insert_file(&corrupt_preset, b"{ not valid preset json");
        io.insert_file(&corrupt_midi, b"{ not valid midi json");
        io.insert_file(&corrupt_generic, b"{ not valid json");

        let mut app = App::new_with_host_io(Project::demo(), proj_path, io).unwrap();
        // Make document dirty so any accidental fallthrough to `load_or_confirm_project`
        // would close FileHub and open `ActiveOverlay::Confirm(ConfirmAction::Open(_))`.
        app.author(crate::ScoreEdit::SetTempo { bpm: 133.0 })
            .unwrap();
        assert!(
            app.document().dirty(),
            "project must be dirty before opening FileHub"
        );

        // 1. Selecting corrupt `.preset.json` inside FileHub Browse tab returns real error & stays in FileHub.
        app.studio(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
            FileHubTab::Browse,
        )))
        .unwrap();
        let preset_idx = app
            .editor()
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "broken.preset.json")
            .expect("broken.preset.json listed in Browse tab");
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::SelectRow(preset_idx)),
        )
        .unwrap();
        let err = app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(
            err.is_err(),
            "corrupt .preset.json while dirty must return parse error, not ConfirmAction::Open"
        );
        assert_eq!(app.bindings().mode_name(), "FILES");
        assert!(
            app.editor().overlays().file_hub().is_some(),
            "FileHub must stay open on corrupt .preset.json"
        );
        assert!(app.document().dirty());

        // 2. Selecting corrupt `.midi.json` inside FileHub Import tab returns real error & stays in FileHub.
        app.studio(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
            FileHubTab::Import,
        )))
        .unwrap();
        let midi_idx = app
            .editor()
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "broken.midi.json")
            .expect("broken.midi.json listed in Import tab");
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::SelectRow(midi_idx)),
        )
        .unwrap();
        let err = app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(
            err.is_err(),
            "corrupt .midi.json while dirty must return parse error, not ConfirmAction::Open"
        );
        assert_eq!(app.bindings().mode_name(), "FILES");
        assert!(app.editor().overlays().file_hub().is_some());

        // 3. Native Finder `ImportAsset` with corrupt `.preset.json` or `.json` while dirty stays in FileHub.
        let request = app.press_key("F").unwrap().file_dialog.unwrap();
        let err = app.session(request.complete(Some(corrupt_preset)));
        assert!(err.is_err());
        assert_eq!(app.bindings().mode_name(), "FILES");
        assert!(app.editor().overlays().file_hub().is_some());

        let request = app.press_key("F").unwrap().file_dialog.unwrap();
        let err = app.session(request.complete(Some(corrupt_generic)));
        assert!(err.is_err());
        assert_eq!(app.bindings().mode_name(), "FILES");
        assert!(app.editor().overlays().file_hub().is_some());
    }

    #[test]
    fn file_hub_midi_profile_auto_closes_on_success_and_stays_open_on_error() {
        let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
        let proj_path = PathBuf::from("/virtual/studio/demo.json");
        let valid_midi = PathBuf::from("/virtual/studio/studio.midi.json");
        let ambig_midi = PathBuf::from("/virtual/studio/controller.json");
        let corrupt_midi = PathBuf::from("/virtual/studio/corrupt.midi.json");

        let mut profile = cadence_core::midi_map::MidiProfile::by_id("minilab3_daw");
        profile.name = "Studio Rig".into();
        io.insert_midi_profile(&valid_midi, profile.clone());
        io.insert_midi_profile(&ambig_midi, profile);
        io.insert_file(&corrupt_midi, b"{ corrupt midi profile");

        let mut app = App::new_with_host_io(Project::demo(), proj_path, io).unwrap();

        // 1. Valid `.midi.json` via FileHub Browse tab closes FileHub and installs custom profile.
        app.studio(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
            FileHubTab::Browse,
        )))
        .unwrap();
        let idx = app
            .editor()
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "studio.midi.json")
            .expect("studio.midi.json listed in Browse tab");
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::SelectRow(idx)),
        )
        .unwrap();
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .expect("valid .midi.json must load cleanly");
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert!(
            app.editor().overlays().file_hub().is_none(),
            "FileHub must auto-close after loading a valid .midi.json"
        );
        assert!(app.status().contains("Studio Rig"));
        assert_eq!(
            app.midi().custom_profile().map(|p| p.name.as_str()),
            Some("Studio Rig")
        );

        // 2. Valid `.midi.json` via FileHub Import tab also auto-closes FileHub.
        app.studio(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
            FileHubTab::Import,
        )))
        .unwrap();
        let imp_idx = app
            .editor()
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "studio.midi.json")
            .expect("studio.midi.json listed in Import tab");
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::SelectRow(imp_idx)),
        )
        .unwrap();
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .expect("valid .midi.json via Import tab must load cleanly");
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert!(app.editor().overlays().file_hub().is_none());

        // 3. Ambiguously named `.json` containing a valid MidiProfile via Finder also auto-closes FileHub.
        app.studio(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
            FileHubTab::Quick,
        )))
        .unwrap();
        let request = app.press_key("F").unwrap().file_dialog.unwrap();
        app.session(request.complete(Some(ambig_midi)))
            .expect("valid MidiProfile .json via Finder must load cleanly");
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert!(app.editor().overlays().file_hub().is_none());

        // 4. Corrupt `.midi.json` via FileHub Browse stays in FileHub and surfaces error without clobbering state.
        app.studio(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
            FileHubTab::Browse,
        )))
        .unwrap();
        let bad_idx = app
            .editor()
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "corrupt.midi.json")
            .expect("corrupt.midi.json listed in Browse tab");
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::SelectRow(bad_idx)),
        )
        .unwrap();
        let err = app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(err.is_err(), "corrupt .midi.json must surface error");
        assert_eq!(
            app.bindings().mode_name(),
            "FILES",
            "FileHub mode must remain active on corrupt .midi.json"
        );
        assert!(
            app.editor().overlays().file_hub().is_some(),
            "FileHub overlay must stay open on corrupt .midi.json"
        );
        assert_eq!(
            app.midi().custom_profile().map(|p| p.name.as_str()),
            Some("Studio Rig"),
            "failed load must preserve previously loaded MIDI profile"
        );
    }

    #[test]
    fn file_hub_five_tabs_directory_cursor_memory_recent_cap_and_quick_jumps() {
        let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
        io.set_home_dir("/virtual/home");
        io.insert_file("/virtual/home/home-sketch.json", b"{}");
        io.create_dir("/virtual/studio/alpha");
        io.create_dir("/virtual/studio/beta/deep");
        io.insert_file("/virtual/studio/beta/deep/nested.json", b"{}");
        io.create_dir("/virtual/studio/empty");
        io.insert_file("/virtual/studio/gamma.json", b"{}");

        // Populate 11 existing recent projects to verify Quick caps unfiltered RECENT at 8
        // while `/` search matches across all recents + current folder.
        let mut recent_paths = Vec::new();
        for idx in 0..11 {
            let p = PathBuf::from(format!("/virtual/recents/song-{idx:02}.json"));
            io.insert_file(&p, b"{}");
            recent_paths.push(p);
        }

        let mut app = App::new_with_host_io(
            Project::demo(),
            PathBuf::from("/virtual/studio/session.json"),
            io.clone(),
        )
        .unwrap();
        app.apply_config(cadence_core::config::UserConfig {
            recent_projects: recent_paths,
            ..app.config().clone()
        })
        .unwrap();

        // 1. `Ctrl+f` opens Quick Open: zero directory clutter, capped at 8 RECENT entries.
        app.press_keys(["Ctrl+f"]).unwrap();
        {
            let hub = app.editor().overlays().file_hub().unwrap();
            assert_eq!(hub.tab, FileHubTab::Quick);
            assert_eq!(hub.entries[0].kind, FileEntryKind::NewProject);
            assert!(
                hub.entries.iter().all(|e| e.section != "FILES"),
                "Quick Open must not stack FILES below Recent/Examples"
            );
            let recent_count = hub.entries.iter().filter(|e| e.section == "RECENT").count();
            assert_eq!(
                recent_count, 8,
                "Unfiltered Quick Open caps RECENT at 8 entries"
            );
        }

        // 2. `/` search on Quick matches older recents (>8) AND current-folder files/dirs!
        app.press_keys([
            crate::KeyStep::text("/song-10"),
            crate::KeyStep::stroke("Enter"),
        ])
        .unwrap();
        assert!(app
            .editor()
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.section == "RECENT" && e.label == "song-10.json"));
        app.press_keys(["Esc"]).unwrap(); // clears filter, stays in FileHub
        assert_eq!(app.bindings().mode_name(), "FILES");
        app.press_keys([
            crate::KeyStep::text("/gamma"),
            crate::KeyStep::stroke("Enter"),
        ])
        .unwrap();
        assert!(app
            .editor()
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.section == "CURRENT FOLDER" && e.label == "gamma.json"));
        app.press_keys(["Esc"]).unwrap();

        // 3. `2` switches to dedicated Browse tab; cursor lands on first child (`alpha/`), NOT `..`.
        app.press_keys(["2"]).unwrap();
        {
            let hub = app.editor().overlays().file_hub().unwrap();
            assert_eq!(hub.tab, FileHubTab::Browse);
            assert_eq!(hub.entries[0].kind, FileEntryKind::ParentDir);
            assert_eq!(hub.cursor, 1, "Browse must land on first real child entry");
            assert_eq!(hub.entries[hub.cursor].label, "alpha/");
        }

        // 4. Move to `beta/`, Enter -> lands on `deep/` (index 1); Enter -> lands on `nested.json` (index 1).
        app.press_keys(["Down", "Enter"]).unwrap();
        {
            let hub = app.editor().overlays().file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio/beta"));
            assert_eq!(hub.cursor, 1);
            assert_eq!(hub.entries[hub.cursor].label, "deep/");
        }
        app.press_keys(["Enter"]).unwrap();
        {
            let hub = app.editor().overlays().file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio/beta/deep"));
            assert_eq!(hub.cursor, 1);
            assert_eq!(hub.entries[hub.cursor].label, "nested.json");
        }

        // 5. Backspace restores focus onto `deep/`; Enter on `..` restores focus onto `beta/`!
        app.press_keys(["Backspace"]).unwrap();
        {
            let hub = app.editor().overlays().file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio/beta"));
            assert_eq!(
                hub.entries[hub.cursor].label, "deep/",
                "Backspace must restore cursor onto exited folder"
            );
        }
        app.press_keys(["0", "Enter"]).unwrap(); // index 0 = `.. (Parent Directory)`
        {
            let hub = app.editor().overlays().file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio"));
            assert_eq!(
                hub.entries[hub.cursor].label, "beta/",
                "Enter on .. must restore cursor onto exited folder"
            );
        }

        // 6. Entering an empty folder lands cleanly on `..` (index 0); Backspace restores onto `empty/`.
        app.press_keys(["Down", "Enter"]).unwrap(); // `empty/` is right after `beta/`
        {
            let hub = app.editor().overlays().file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio/empty"));
            assert_eq!(hub.cursor, 0);
            assert_eq!(hub.entries[0].kind, FileEntryKind::ParentDir);
        }
        app.press_keys(["Backspace"]).unwrap();
        assert_eq!(
            app.editor().overlays().file_hub().unwrap().entries
                [app.editor().overlays().file_hub().unwrap().cursor]
                .label,
            "empty/"
        );

        // 7. `~` jumps to Home directory and `.` jumps back to project directory.
        app.press_keys(["~"]).unwrap();
        {
            let hub = app.editor().overlays().file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/home"));
            assert_eq!(hub.entries[hub.cursor].label, "home-sketch.json");
        }
        app.press_keys(["."]).unwrap();
        {
            let hub = app.editor().overlays().file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio"));
            assert_eq!(hub.entries[hub.cursor].label, "alpha/");
        }

        // 8. Numeric tab shortcuts `1`..=`5` switch cleanly across all 5 tabs.
        app.press_keys(["3"]).unwrap();
        assert_eq!(
            app.editor().overlays().file_hub().unwrap().tab,
            FileHubTab::Save
        );
        app.press_keys(["4"]).unwrap();
        assert_eq!(
            app.editor().overlays().file_hub().unwrap().tab,
            FileHubTab::Import
        );
        app.press_keys(["5"]).unwrap();
        assert_eq!(
            app.editor().overlays().file_hub().unwrap().tab,
            FileHubTab::Export
        );
        app.press_keys(["1"]).unwrap();
        assert_eq!(
            app.editor().overlays().file_hub().unwrap().tab,
            FileHubTab::Quick
        );
    }

    #[test]
    fn filter_groove_bank_picker_file_hub_and_command_loader() {
        use cadence_core::filter_patterns::{FilterEnvPreset, FilterGrooveCatalog};

        let make_bank = |grooves: Vec<FilterEnvPreset>| -> FilterGrooveCatalog {
            FilterGrooveCatalog::from_grooves(grooves).unwrap()
        };
        let preset = |id: u8, name: &str| -> FilterEnvPreset {
            FilterEnvPreset {
                id,
                name: name.into(),
                category: "Acid".into(),
                resolution: 16,
                length: 4,
                smooth_attack: false,
                steps: vec![127, 0, 96, 0],
            }
        };

        let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
        io.insert_filter_grooves_file(
            "/virtual/studio/presets/filter_grooves.json",
            make_bank(vec![preset(0, "00 Default Pulse")]),
        );
        io.insert_filter_grooves_file(
            "/virtual/studio/banks/acid_house.grooves.json",
            make_bank(vec![preset(0, "00 Acid Surge"), preset(1, "01 Acid Gate")]),
        );
        io.insert_filter_grooves_file(
            "/virtual/studio/custom_grooves.json",
            make_bank(vec![preset(5, "05 Weird Polyrhythm")]),
        );
        io.insert_file("/virtual/studio/broken.grooves.json", b"{ broken bank");

        let mut app = App::new_with_host_io(
            Project::demo(),
            PathBuf::from("/virtual/studio/session.json"),
            io.clone(),
        )
        .unwrap();

        // Add a Filter effect so Groove Browser can open cleanly.
        let rack_id = app.document().project().racks[0].id;
        app.author(crate::RackOp::AddEffect {
            rack: RackRef::Rack(rack_id),
            kind: cadence_core::mixer::EffectKindTag::Filter,
        })
        .unwrap();
        assert_eq!(app.assets().filter_grooves().len(), 1);
        assert_eq!(
            app.assets().filter_grooves().preset(0).name,
            "00 Default Pulse"
        );

        // 1. Action::LoadGrooveBank loads custom bank, updates RT bank & GrooveBrowser source label.
        let out = app
            .session(crate::SessionOp::LoadGrooveBank {
                path: PathBuf::from("banks/acid_house.grooves.json"),
            })
            .unwrap();
        assert!(out.changed);
        assert_eq!(app.assets().filter_grooves().len(), 2);
        assert_eq!(app.assets().filter_grooves().preset(1).name, "01 Acid Gate");
        assert_eq!(app.playback().audio_score().mixer.filter_grooves.len(), 2);

        app.studio(crate::StudioCommand::BrowseFilterGrooves(
            app.editor().active_filter_device(app.document().project()),
        ))
        .unwrap();
        let gb = app
            .projection(&Default::default())
            .groove_browser()
            .expect("GrooveBrowser open");
        assert_eq!(gb.bank_source, "acid_house.grooves.json");
        assert_eq!(gb.total_count, 2);

        // 2. Pressing `o` inside GrooveBrowser closes it cleanly and opens File Hub Import focused on GROOVE bank.
        app.press_keys(["o"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "FILES");
        {
            let hub = app
                .editor()
                .overlays()
                .file_hub()
                .expect("FileHub open after o");
            assert_eq!(hub.tab, FileHubTab::Import);
            let cur = &hub.entries[hub.cursor];
            assert_eq!(cur.kind, FileEntryKind::FilterGrooveBank);
            assert_eq!(cur.kind.badge(), "GROOVE");
            let preview = hub
                .preview_cache
                .get(&cur.path)
                .map(String::as_str)
                .unwrap_or("");
            assert!(
                preview.starts_with("Filter Groove Bank · "),
                "expected groove bank preview, got '{preview}'"
            );
        }
        app.press_keys(["Esc"]).unwrap();

        // 3. Action::ReloadGrooveBank restores the search-root `presets/filter_grooves.json` bank.
        app.session(crate::SessionOp::ReloadGrooveBank).unwrap();
        assert_eq!(app.assets().filter_grooves().len(), 1);
        assert_eq!(
            app.assets().filter_grooves().preset(0).name,
            "00 Default Pulse"
        );

        // 4. Opening File Hub groove bank picker -> navigating Browse -> banks/acid_house.grooves.json auto-closes.
        app.studio(crate::StudioCommand::FileHub(
            crate::FileHubTarget::LoadGrooveBank,
        ))
        .unwrap();
        assert_eq!(app.bindings().mode_name(), "FILES");
        app.press_keys(["2"]).unwrap(); // Browse tab
        let banks_idx = app
            .editor()
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "banks/")
            .expect("banks/ folder listed");
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::SelectRow(banks_idx)),
        )
        .unwrap();
        app.press_keys(["Enter"]).unwrap(); // enters banks/, lands on acid_house.grooves.json
        assert_eq!(
            app.editor().overlays().file_hub().unwrap().entries
                [app.editor().overlays().file_hub().unwrap().cursor]
                .kind,
            FileEntryKind::FilterGrooveBank
        );
        app.press_keys(["Enter"]).unwrap(); // loads & auto-closes
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert!(app.editor().overlays().file_hub().is_none());
        assert_eq!(app.assets().filter_grooves().len(), 2);

        // 5. Ambiguously named `.json` groove bank via Finder (`OpenProject` & `ImportAsset`) loads & closes cleanly.
        app.studio(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
            FileHubTab::Import,
        )))
        .unwrap();
        let request = app.press_key("F").unwrap().file_dialog.unwrap();
        app.session(request.complete(Some(PathBuf::from("/virtual/studio/custom_grooves.json"))))
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert!(app.editor().overlays().file_hub().is_none());
        assert_eq!(
            app.assets().filter_grooves().preset(5).name,
            "05 Weird Polyrhythm"
        );

        // 6. Corrupt explicit `*.grooves.json` while project is dirty returns Err, stays in FileHub (never ConfirmAction::Open),
        //    and preserves the active bank.
        app.author(crate::ScoreEdit::SetTempo { bpm: 131.0 })
            .unwrap();
        assert!(app.document().dirty());
        app.studio(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
            FileHubTab::Browse,
        )))
        .unwrap();
        let bad_idx = app
            .editor()
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "broken.grooves.json")
            .expect("broken.grooves.json listed");
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::SelectRow(bad_idx)),
        )
        .unwrap();
        let err = app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(err.is_err());
        assert_eq!(app.bindings().mode_name(), "FILES");
        assert!(app.editor().overlays().file_hub().is_some());
        assert_eq!(
            app.assets().filter_grooves().preset(5).name,
            "05 Weird Polyrhythm",
            "failed groove bank load must preserve previous bank"
        );
    }

    #[test]
    fn file_hub_rejects_ctrl_alt_leaks_and_handles_export_edit_before_tab_switch() {
        let mut app = App::new_in_memory(Project::demo(), "/virtual/song.json".into()).unwrap();

        // 1. Save path edit rejects Ctrl+s / Ctrl+a / Alt+z instead of typing characters.
        app.studio(crate::StudioCommand::FileHub(crate::FileHubTarget::Tab(
            FileHubTab::Save,
        )))
        .unwrap();
        app.press_keys(["Down", "e"]).unwrap();
        let orig_path = app
            .editor()
            .overlays()
            .file_hub()
            .unwrap()
            .editing_field
            .clone()
            .expect("Save As path edit active");
        for ev in [
            KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL),
            KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL),
            KeyEvent::new(KeyCode::Char('z'), KeyModifiers::ALT),
        ] {
            app.key(ev).unwrap();
        }
        assert_eq!(
            app.editor()
                .overlays()
                .file_hub()
                .unwrap()
                .editing_field
                .as_deref(),
            Some(orig_path.as_str()),
            "Ctrl/Alt chords must never type characters into FileHub path editor"
        );
        app.press_keys(["Esc"]).unwrap();

        // 2. Unhandled Ctrl+1..5 does not switch FileHub tabs.
        assert_eq!(
            app.editor().overlays().file_hub().unwrap().tab,
            FileHubTab::Save
        );
        app.key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::CONTROL))
            .unwrap();
        assert_eq!(
            app.editor().overlays().file_hub().unwrap().tab,
            FileHubTab::Save
        );

        // 3. Export edit sub-mode handles keys BEFORE global tab-switching keys (`1`, `2`).
        app.press_keys(["5"]).unwrap();
        assert_eq!(
            app.editor().overlays().file_hub().unwrap().tab,
            FileHubTab::Export
        );
        app.press_keys(["e"]).unwrap();
        assert!(app.editor().overlays().file_hub().unwrap().editing_export);
        for key in [KeyCode::Char('1'), KeyCode::Char('2')] {
            app.key(KeyEvent::new(key, KeyModifiers::NONE)).unwrap();
            assert_eq!(
                app.editor().overlays().file_hub().unwrap().tab,
                FileHubTab::Export,
                "Export edit mode must not switch tabs on {key:?}"
            );
            assert!(app.editor().overlays().file_hub().unwrap().editing_export);
        }
        app.press_keys(["Esc"]).unwrap();
        assert!(!app.editor().overlays().file_hub().unwrap().editing_export);
        assert_eq!(
            app.editor().overlays().file_hub().unwrap().tab,
            FileHubTab::Export
        );
    }
}
