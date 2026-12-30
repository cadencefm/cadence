//! Tabbed Project & File Hub (`Ctrl+F`, `Ctrl+Shift+O`, `Ctrl+Shift+S`, `Ctrl+Shift+E`):
//! Quick Open (New/Recent/Examples/Takes), dedicated Browse directory manager,
//! Save & Portable Bundle exporter, `.rbs` & Preset importer, and Master / Per-Channel
//! Stems WAV exporter — 100% pure data (native OS dialogs stay behind `HostBridge` via
//! `FileDialogRequest`).
mod actions;
mod browse;

use crate::preview_browser::{FilterCommand, FilterInput, FilterListKeyOutcome};
use crate::*;
use cadence_core::wav::{WavDepth, WavFormat};
use std::collections::HashMap;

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

/// Identifies one native project save prompt in its originating File Hub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectSaveRequest(crate::generation::Generation);

/// Request from `cadence-app` for the GUI host to open a native OS Finder / file dialog.
/// A save opens on the `suggested` file, in the folder its row shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileDialogRequest {
    OpenProject,
    SaveProjectAs {
        suggested: PathBuf,
        request: ProjectSaveRequest,
    },
    SaveBundleDir {
        suggested: PathBuf,
    },
    SaveRackPreset {
        suggested: PathBuf,
    },
    SaveMidiProfile {
        suggested: PathBuf,
    },
    SaveTake {
        suggested: PathBuf,
    },
    ImportAsset,
    ExportWav {
        suggested: PathBuf,
    },
    ExportStemsDir {
        suggested: PathBuf,
    },
    PickSampleDir,
    PickPresetDir,
    PickWorkflowSampleFolder,
}

/// Post-export telemetry surfaced inside the File Hub's Export Audio tab.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportSummary {
    pub target: String,
    pub files_written: usize,
    pub duration_sec: f64,
    /// Peaks of the mix itself, which can be above what the file can hold.
    pub peak_left_db: f64,
    pub peak_right_db: f64,
    pub rms_db: f64,
    /// Every file above full scale. A stem can go over when the full mix doesn't.
    pub over: Vec<Overshoot>,
    pub format: WavFormat,
    pub sample_rate: u32,
}

/// A file whose mix went above full scale.
#[derive(Clone, Debug, PartialEq)]
pub struct Overshoot {
    pub file: String,
    pub db: f64,
    pub samples: u64,
}

impl ExportSummary {
    /// Whether a file lost its peaks.
    pub fn clipped(&self) -> bool {
        self.format.clips() && !self.over.is_empty()
    }

    /// Whether the files hold the mix as it was, and how far to turn it down if not.
    pub fn headroom(&self) -> String {
        let Some(worst) = self.over.iter().max_by(|a, b| a.db.total_cmp(&b.db)) else {
            return "no clipping".into();
        };
        // Rounded up, so that turning down by this much is always enough.
        let db = (worst.db * 10.0).ceil() / 10.0;
        let place = match (self.files_written, self.over.len()) {
            (1, _) => format!(" in {} samples", worst.samples),
            (_, 1) => format!(" in {}", worst.file),
            (_, files) => format!(" in {}, the most of {files} files", worst.file),
        };
        match self.format.clips() {
            true => format!("clipped by {db:.1} dB{place}"),
            false => format!("{db:.1} dB above full scale{place}, kept"),
        }
    }
}

impl std::fmt::Display for ExportSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Exported {} ({} file{}, {:.1}s · peak {:+.1}/{:+.1} dBFS · {})",
            self.target,
            self.files_written,
            if self.files_written == 1 { "" } else { "s" },
            self.duration_sec,
            self.peak_left_db,
            self.peak_right_db,
            self.headroom()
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
}

impl FileEntryKind {
    pub fn badge(self) -> &'static str {
        match self {
            Self::NewProject => "NEW",
            Self::ParentDir | Self::Dir => "DIR",
            Self::Bundle => "BUNDLE",
            Self::Project => "PROJ",
            Self::Example => "EXAMPLE",
            Self::Take => "TAKE",
            Self::ExternalImport(badge) => badge,
            Self::RackPreset => "PRESET",
            Self::FilterGrooveBank => "GROOVE",
            Self::MidiProfile => "MIDI",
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

/// A dispatch temporarily owns the active hub while its command can change
/// the stack. Only the matching suspended frame may receive the result.
pub(crate) struct FileHubDispatch {
    token: Arc<()>,
    hub: FileHubState,
}

impl FileHubDispatch {
    pub(crate) fn restore<'a>(self, mut hubs: impl Iterator<Item = &'a mut FileHubState>) {
        if let Some(slot) = hubs.find(|hub| {
            hub.pending
                .as_ref()
                .is_some_and(|token| Arc::ptr_eq(token, &self.token))
        }) {
            *slot = self.hub;
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct FileHubState {
    pending: Option<Arc<()>>,
    after_save: Option<ConfirmAction>,
    save_dialog: Option<ProjectSaveRequest>,
    pub tab: FileHubTab,
    pub dir: PathBuf,
    pub entries: Vec<FileHubEntry>,
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub query: String,
    pub input: FilterInput,
    pub editing_field: Option<String>,
    pub editing_export: bool,
    pub save_as_path: String,
    pub bundle_dir: String,
    pub preset_path: String,
    pub midi_profile_path: String,
    pub take_path: String,
    arrangement_mode: ExportMode,
    pub export_scope: ExportScopeKind,
    pub export_custom_bars: u32,
    master_wav: String,
    stems_dir: String,
    take_wav: String,
    pub preview_cache: HashMap<PathBuf, String>,
}

/// One line of the Export tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExportRow {
    Mode,
    Scope,
    Rate,
    Depth,
    Dither,
    Destination,
    Render,
}

impl ExportRow {
    /// The lines on screen, from the top. Only 16-bit files have a use for dither.
    pub(crate) fn listed(depth: WavDepth) -> &'static [Self] {
        match depth {
            WavDepth::Pcm16 => &[
                Self::Mode,
                Self::Scope,
                Self::Rate,
                Self::Depth,
                Self::Dither,
                Self::Destination,
                Self::Render,
            ],
            WavDepth::Pcm24 | WavDepth::Float32 => &[
                Self::Mode,
                Self::Scope,
                Self::Rate,
                Self::Depth,
                Self::Destination,
                Self::Render,
            ],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HubRow {
    Command,
    Preview,
}

impl FileHubState {
    pub(crate) fn saving_before_replacement(&self) -> bool {
        matches!(self.after_save, Some(ConfirmAction::Project(_)))
    }

    pub(crate) fn select_row(
        &mut self,
        row: usize,
        preview: Option<String>,
        depth: WavDepth,
    ) -> Option<HubRow> {
        if row >= self.row_count(depth) {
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

    fn begin_dispatch(&mut self) -> Option<FileHubDispatch> {
        if self.pending.is_some() {
            return None;
        }
        let token = Arc::new(());
        let hub = std::mem::take(self);
        self.pending = Some(Arc::clone(&token));
        Some(FileHubDispatch { token, hub })
    }

    /// Lines in this tab when songs are exported at `depth`.
    pub(crate) fn row_count(&self, depth: WavDepth) -> usize {
        match self.tab {
            FileHubTab::Quick | FileHubTab::Browse | FileHubTab::Import => self.entries.len(),
            FileHubTab::Save => 6,
            FileHubTab::Export => ExportRow::listed(depth).len(),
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
        match self.export_scope {
            ExportScopeKind::ActiveTake => self.take_wav = path,
            _ => match self.arrangement_mode {
                ExportMode::MasterWav => self.master_wav = path,
                ExportMode::MasterAndStems => self.stems_dir = path,
            },
        }
    }
}

pub(super) fn slugify(title: &str) -> String {
    crate::slugify(title, "cadence-song", None)
}

impl App {
    /// Open the tabbed GPU File Hub modal directly onto `tab`.
    pub fn open_file_hub(&mut self, tab: FileHubTab) {
        self.open_file_hub_sheet(tab, None);
    }

    pub(crate) fn open_save_before(&mut self, action: ConfirmAction) {
        self.open_file_hub_sheet(FileHubTab::Save, Some(action));
        self.set_status("Choose a save path before continuing");
    }

    fn open_file_hub_sheet(&mut self, tab: FileHubTab, after_save: Option<ConfirmAction>) {
        let slug = slugify(&self.doc().project().title);
        let dir = self.doc().asset_base().clone();
        let save_as_path = if self.doc().is_untitled() {
            dir.join(format!("{slug}.json")).display().to_string()
        } else {
            self.doc().save_path().display().to_string()
        };
        let bundle_dir = dir.join(format!("{slug}-bundle")).display().to_string();
        let preset_name = self
            .active_voice_rack_id()
            .and_then(|id| self.rack(id))
            .map(|r| slugify(&r.name))
            .unwrap_or_else(|| "rack".into());
        let preset_path = dir
            .join("presets")
            .join(format!("{preset_name}.preset.json"))
            .display()
            .to_string();
        let midi_profile_path = self
            .config()
            .midi_profile_path
            .clone()
            .or_else(|| self.own_midi_profile_file())
            .unwrap_or_else(|| dir.join("my_controller.midi.json"))
            .display()
            .to_string();
        let take_path = dir
            .join("takes")
            .join(format!("{slug}.take.jsonl"))
            .display()
            .to_string();
        let output = |name: String| dir.join(name).display().to_string();
        let master_wav = output(format!("{slug}.wav"));
        let stems_dir = output(format!("{slug}-stems"));
        let take_wav = output(format!("{slug}-take.wav"));
        let export_custom_bars = self.doc().project().bars.get() as u32;

        let mut state = FileHubState {
            pending: None,
            save_dialog: None,
            after_save,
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
            master_wav,
            stems_dir,
            take_wav,
            preview_cache: HashMap::new(),
        };
        self.refresh_file_hub_entries(&mut state);
        if state.after_save.is_some() {
            state.cursor = 1;
        }
        if tab == FileHubTab::Browse {
            state.cursor = browse::first_dir_entry_cursor(&state.entries);
            self.warm_file_hub_preview(&mut state);
        }
        self.open_sheet_overlay(ActiveOverlay::FileHub(Box::new(state)));
        self.set_status(format!("File Hub · {}", tab.label()));
    }

    /// Switch active File Hub tab cleanly, clearing any search filter and setting
    /// the initial cursor (`Browse` lands on the first child entry rather than `..`).
    pub(super) fn switch_file_hub_tab(&mut self, hub: &mut FileHubState, tab: FileHubTab) {
        hub.save_dialog = None;
        if tab != FileHubTab::Save {
            hub.after_save = None;
        }
        hub.tab = tab;
        self.set_status(format!("File Hub · {}", tab.label()));
        hub.query.clear();
        hub.input.finish_search();
        hub.editing_export = false;
        self.refresh_file_hub_entries(hub);
        hub.cursor = if tab == FileHubTab::Browse {
            browse::first_dir_entry_cursor(&hub.entries)
        } else {
            0
        };
        if tab.is_list_tab() {
            self.warm_file_hub_preview(hub);
        }
    }

    /// Open File Hub on the Quick Open tab focused on `.take.jsonl` live takes when present.
    pub fn open_file_hub_for_take_load(&mut self) {
        self.open_file_hub(FileHubTab::Quick);
        if let Some(mut hub) = self.overlays_mut().take_file_hub() {
            if let Some(idx) = hub
                .entries
                .iter()
                .position(|e| e.kind == FileEntryKind::Take)
            {
                hub.cursor = idx;
                self.warm_file_hub_preview(&mut hub);
            }
            self.open_sheet_overlay(ActiveOverlay::FileHub(hub));
        }
        self.set_status("File Hub · Choose a take to load");
    }

    /// Open File Hub on the Save tab pre-positioned on `Save Active Live Take`.
    pub fn open_file_hub_for_take_save(&mut self) {
        let suggested = self.suggested_take_path();
        self.open_file_hub(FileHubTab::Save);
        if let Some(hub) = self.overlays_mut().file_hub_mut() {
            hub.cursor = 5;
            hub.take_path = suggested
                .map(|path| path.display().to_string())
                .unwrap_or_default();
        }
        self.set_status("Save Take As · choose a destination");
    }

    /// Open File Hub on the Import tab focused on discovered Filter Groove Banks when present.
    pub fn open_file_hub_for_groove_bank_load(&mut self) {
        self.open_file_hub(FileHubTab::Import);
        if let Some(mut hub) = self.overlays_mut().take_file_hub() {
            if let Some(idx) = hub
                .entries
                .iter()
                .position(|e| e.kind == FileEntryKind::FilterGrooveBank)
            {
                hub.cursor = idx;
                self.warm_file_hub_preview(&mut hub);
            }
            self.open_sheet_overlay(ActiveOverlay::FileHub(hub));
        }
        self.set_status("File Hub · Choose a filter groove bank (.json)");
    }

    /// Open File Hub on the Import tab focused on `.midi.json` custom profiles when present.
    pub fn open_file_hub_for_midi_profile_load(&mut self) {
        self.open_file_hub(FileHubTab::Import);
        if let Some(mut hub) = self.overlays_mut().take_file_hub() {
            if let Some(idx) = hub
                .entries
                .iter()
                .position(|e| e.kind == FileEntryKind::MidiProfile)
            {
                hub.cursor = idx;
                self.warm_file_hub_preview(&mut hub);
            }
            self.open_sheet_overlay(ActiveOverlay::FileHub(hub));
        }
        self.set_status("File Hub · Choose a MIDI profile (.midi.json)");
    }

    /// Open File Hub on the Save tab pre-positioned on `Save Active MIDI Profile`.
    pub fn open_file_hub_for_midi_profile_save(&mut self) {
        self.open_file_hub(FileHubTab::Save);
        if let Some(hub) = self.overlays_mut().file_hub_mut() {
            hub.cursor = 4;
        }
        self.set_status("File Hub · Save Active MIDI Profile · Click or Enter write · F Finder");
    }

    pub fn record_export_summary(&mut self, summary: ExportSummary) {
        let message = self.session_mut().record_export(summary);
        self.set_status(message);
    }

    pub(crate) fn handle_file_hub(&mut self, key: KeyEvent) -> Result<Outcome> {
        let Some(mut dispatch) = self
            .overlays_mut()
            .file_hub_mut()
            .and_then(FileHubState::begin_dispatch)
        else {
            return Ok(Outcome::default());
        };
        let result = self.handle_file_hub_inner(&mut dispatch.hub, key);
        self.overlays_mut().finish_file_hub(dispatch);
        result
    }

    fn handle_file_hub_inner(&mut self, hub: &mut FileHubState, key: KeyEvent) -> Result<Outcome> {
        // 1. Inline path editor active (Save As / Bundle / Preset / Export Dest).
        if let Some(mut buf) = hub.editing_field.take() {
            match key.code {
                KeyCode::Esc => {
                    return Ok(Outcome::default());
                }
                KeyCode::Enter => {
                    let home = self.io().home_dir();
                    let buf = cadence_core::store::expand_home(&buf, home.as_deref())
                        .display()
                        .to_string();
                    match (hub.tab, hub.cursor) {
                        (FileHubTab::Save, 1) => hub.save_as_path = buf,
                        (FileHubTab::Save, 2) => hub.bundle_dir = buf,
                        (FileHubTab::Save, 3) => hub.preset_path = buf,
                        (FileHubTab::Save, 4) => hub.midi_profile_path = buf,
                        (FileHubTab::Save, 5) => hub.take_path = buf,
                        (FileHubTab::Export, _) => hub.set_export_dest(buf),
                        _ => {}
                    }
                    self.set_status("Path updated · confirm to continue");
                    return Ok(Outcome::default());
                }
                KeyCode::Backspace => {
                    buf.pop();
                    hub.editing_field = Some(buf);
                    return Ok(Outcome::default());
                }
                crate::commands::CLEAR_TEXT if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    buf.clear();
                    hub.editing_field = Some(buf);
                    return Ok(Outcome::default());
                }
                KeyCode::Char(c)
                    if !c.is_control()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && buf.len() < 512 =>
                {
                    buf.push(c);
                    hub.editing_field = Some(buf);
                    return Ok(Outcome::default());
                }
                _ => {
                    hub.editing_field = Some(buf);
                    return Ok(Outcome::default());
                }
            }
        }

        if hub.tab.is_list_tab() {
            match hub
                .input
                .command(key, &hub.query, hub.cursor, || hub.entries.len(), 8, 64)
            {
                FilterCommand::Query(query) => {
                    hub.query = query;
                    self.refresh_file_hub_entries(hub);
                    hub.cursor = if hub.query.is_empty() && hub.tab == FileHubTab::Browse {
                        browse::first_dir_entry_cursor(&hub.entries)
                    } else {
                        0
                    };
                    self.warm_file_hub_preview(hub);
                    return Ok(Outcome::default());
                }
                FilterCommand::Select(row) => {
                    hub.cursor = row;
                    self.warm_file_hub_preview(hub);
                    return Ok(Outcome::default());
                }
                FilterCommand::Action(
                    FilterListKeyOutcome::Ignored | FilterListKeyOutcome::SearchStarted,
                ) => return Ok(Outcome::default()),
                FilterCommand::Action(_) => {}
            }
        }

        // Reject unhandled Ctrl/Alt chords before Export edit mode and tab-switching keys.
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return Ok(Outcome::default());
        }

        // 2b. Export tab value-edit sub-mode runs BEFORE global tab-switching keys (`H`/`L`/`Tab`/`1..5`/`F`).
        if hub.tab == FileHubTab::Export && hub.editing_export {
            if key.code == KeyCode::Esc {
                hub.editing_export = false;
                self.set_status("File Hub · Export browse");
                return Ok(Outcome::default());
            }
            if key.code == crate::commands::browser::PLAY && key.kind != KeyEventKind::Repeat {
                return self.apply_play(!self.session().performance().playing);
            }
            return self.handle_file_hub_export_key(hub, key);
        }

        // 3. Global File Hub keys: Esc clears active filter first then closes, H/L / Tab / 1-5 switch tabs,
        //    Space toggles transport, 0/$/G/End/PgUp/PgDn navigate rows, F native OS Finder.
        let max_row = hub.row_count(self.config().export_depth).saturating_sub(1);
        match key.code {
            KeyCode::Esc => {
                self.overlays_mut().take_file_hub();
                return Ok(Outcome::default());
            }
            crate::commands::browser::PLAY if key.kind != KeyEventKind::Repeat => {
                return self.apply_play(!self.session().performance().playing);
            }
            KeyCode::Char('0') => {
                hub.cursor = 0;
                if hub.tab.is_list_tab() {
                    self.warm_file_hub_preview(hub);
                }
                return Ok(Outcome::default());
            }
            KeyCode::Char('$' | 'G') | KeyCode::End => {
                hub.cursor = max_row;
                if hub.tab.is_list_tab() {
                    self.warm_file_hub_preview(hub);
                }
                return Ok(Outcome::default());
            }
            KeyCode::PageUp => {
                hub.cursor = hub.cursor.saturating_sub(8);
                if hub.tab.is_list_tab() {
                    self.warm_file_hub_preview(hub);
                }
                return Ok(Outcome::default());
            }
            KeyCode::PageDown => {
                hub.cursor = (hub.cursor + 8).min(max_row);
                if hub.tab.is_list_tab() {
                    self.warm_file_hub_preview(hub);
                }
                return Ok(Outcome::default());
            }
            crate::commands::dialog::ADVANCE => {
                let next = hub.tab.cycle(1);
                self.switch_file_hub_tab(hub, next);
                return Ok(Outcome::default());
            }
            crate::commands::dialog::BACK => {
                let prev = hub.tab.cycle(-1);
                self.switch_file_hub_tab(hub, prev);
                return Ok(Outcome::default());
            }
            KeyCode::Char(c @ '1'..='9') => {
                if let Some(&next) = FileHubTab::ALL.get(usize::from(c as u8 - b'1')) {
                    self.switch_file_hub_tab(hub, next);
                    return Ok(Outcome::default());
                }
            }
            crate::commands::browser::SYSTEM_DIALOG => {
                return Ok(self.request_file_hub_dialog(hub));
            }
            _ => {}
        }

        // 4. Per-tab interaction.
        match hub.tab {
            FileHubTab::Quick | FileHubTab::Browse | FileHubTab::Import => {
                self.handle_file_hub_browse_key(hub, key)
            }
            FileHubTab::Save => self.handle_file_hub_save_key(hub, key),
            FileHubTab::Export => self.handle_file_hub_export_key(hub, key),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Project;
    use cadence_core::mixer::RackRef;
    use cadence_core::runtime::{AudioSnapshot, RackMeter};

    #[test]
    fn saving_before_opening_a_song_keeps_both_when_the_name_is_taken() {
        let io = Arc::new(MemoryHostIo::new("/virtual"));
        let mut app =
            App::new_with_host_io(Project::empty(), "song.json".into(), io.clone()).unwrap();
        app.apply(Action::New {
            title: Some("Untitled".into()),
        })
        .unwrap();
        app.apply(Action::SetTempo { bpm: 137.0 }).unwrap();
        let target = PathBuf::from("/virtual/untitled.json");
        let existing = Project::empty();
        let bpm = existing.bpm;
        io.insert_document(&target, existing, LiveFlags::default());
        app.apply_file_dialog_result(FileDialogRequest::OpenProject, target.clone())
            .unwrap();
        app.press_keys(["Enter"]).unwrap();
        app.press_keys(["Enter"]).unwrap();
        assert!(app.in_confirm_mode());
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.mode_name(), "FILES");
        assert_eq!(app.project().bpm.as_f64(), 137.0);
        assert!(app.dirty());

        // Kept beside it, the song is safe and the one that was chosen opens.
        app.press_keys(["Enter", "Enter"]).unwrap();
        assert_eq!(io.saved_document(&target).unwrap().0.bpm, bpm);
        let kept = io.saved_document("/virtual/untitled-2.json").unwrap().0;
        assert_eq!(kept.bpm.as_f64(), 137.0);
        assert_eq!(app.document().save_path(), &target);
        assert_eq!(app.project().bpm, bpm);
    }

    #[test]
    fn stale_native_save_cannot_accept_a_new_quit_confirmation() {
        let mut app = App::new_in_memory(Project::empty(), "song.json".into()).unwrap();
        app.apply(Action::New { title: None }).unwrap();
        app.apply(Action::SetTempo { bpm: 140.0 }).unwrap();
        let prompt = |app: &mut App| {
            app.press_keys(["Ctrl+q", "Enter", "F"])
                .unwrap()
                .pop()
                .unwrap()
                .file_dialog
                .unwrap()
        };
        let stale = prompt(&mut app);
        app.press_keys(["Esc"]).unwrap();
        let current = prompt(&mut app);
        assert!(app
            .apply_file_dialog_result(stale, "old.json".into())
            .is_err());
        assert!(app.dirty());
        assert!(
            app.apply_file_dialog_result(current, "new.json".into())
                .unwrap()
                .quit
        );
    }

    #[test]
    fn hub_dispatch_follows_the_origin_through_confirmation_and_replacement() {
        let mut app = App::new_in_memory(Project::demo(), "dispatch.json".into()).unwrap();
        app.open_file_hub(FileHubTab::Save);
        let mut edit = app
            .overlays_mut()
            .file_hub_mut()
            .unwrap()
            .begin_dispatch()
            .unwrap();
        edit.hub.cursor = 3;
        app.open_confirm_overlay(ConfirmAction::Quit);
        app.overlays_mut().finish_file_hub(edit);
        assert!(app.overlays().file_hub().is_none());
        app.overlays_mut().take_confirm();
        assert_eq!(app.overlays().file_hub().unwrap().cursor, 3);

        let stale = app
            .overlays_mut()
            .file_hub_mut()
            .unwrap()
            .begin_dispatch()
            .unwrap();
        app.overlays_mut().take_file_hub();
        app.open_file_hub(FileHubTab::Save);
        app.overlays_mut().finish_file_hub(stale);
        assert_eq!(app.overlays().file_hub().unwrap().cursor, 0);
    }

    #[test]
    fn numeric_tab_shortcuts_refresh_status_and_leave_active_filter_text_intact() {
        let mut app = App::new_in_memory(Project::demo(), "demo.json".into()).unwrap();
        app.open_file_hub(FileHubTab::Quick);
        for (i, tab) in FileHubTab::ALL.into_iter().enumerate() {
            app.press_key(&(i + 1).to_string()).unwrap();
            assert_eq!(app.overlays().file_hub().unwrap().tab, tab);
            assert!(app.status().contains(tab.label()));
        }
        app.press_keys(["1", "/", "3"]).unwrap();
        let hub = app.overlays().file_hub().unwrap();
        assert_eq!(hub.tab, FileHubTab::Quick);
        assert_eq!(hub.query, "3");
    }

    /// Where the system's own dialog opens for the row in focus.
    fn suggested_file(app: &mut App) -> String {
        use FileDialogRequest::*;
        let out = app.press_keys(["F"]).unwrap().pop().unwrap();
        match out.file_dialog.unwrap() {
            SaveProjectAs { suggested, .. }
            | SaveRackPreset { suggested }
            | SaveMidiProfile { suggested }
            | SaveTake { suggested }
            | ExportWav { suggested } => suggested.display().to_string(),
            other => panic!("{other:?} names no file"),
        }
    }

    fn render_now(app: &mut App) -> ExportRequest {
        app.press_keys(["End"]).unwrap();
        let out = app.press_keys(["Enter"]).unwrap().pop().unwrap();
        out.export.expect("the last row renders")
    }

    #[test]
    fn a_song_is_exported_in_the_format_that_was_last_chosen() {
        let mut app = App::new_in_memory(Project::demo(), "/virtual/song.json".into()).unwrap();
        let dither = |app: &App| {
            let rows = app.build_file_hub_view(&Default::default()).unwrap().rows;
            let row = rows.into_iter().find(|row| row.badge == "DITHER");
            row.map(|row| row.value)
        };
        app.open_file_hub(FileHubTab::Export);
        assert_eq!(dither(&app), None);
        assert_eq!(render_now(&mut app).format, WavFormat::Pcm24);

        app.press_keys(["0", "Down", "Down", "Down", "e", "Left"])
            .unwrap();
        assert_eq!(dither(&app).as_deref(), Some("On"));
        app.press_keys(["Esc"]).unwrap();
        let dithered = WavFormat::Pcm16 { dither: true };
        assert_eq!(render_now(&mut app).format, dithered);
        app.press_keys(["Up", "Up", "Enter"]).unwrap();
        assert_eq!(dither(&app).as_deref(), Some("Off"));

        app.press_keys(["Esc"]).unwrap();
        app.open_file_hub(FileHubTab::Export);
        let plain = WavFormat::Pcm16 { dither: false };
        assert_eq!(render_now(&mut app).format, plain);
        let picked = FileDialogRequest::ExportWav {
            suggested: "/virtual/mix.wav".into(),
        };
        let out = app.apply_file_dialog_result(picked, "/virtual/mix.wav".into());
        assert_eq!(out.unwrap().export.unwrap().format, plain);
    }

    #[test]
    fn a_song_can_be_exported_at_the_rate_of_the_audio_device() {
        let mut app = App::new_in_memory(Project::demo(), "/virtual/song.json".into()).unwrap();
        assert_eq!(app.export_sample_rates(), [44_100, 48_000, 96_000]);
        app.set_audio_sample_rate_choice(Some(88_200)).unwrap();
        app.open_file_hub(FileHubTab::Export);
        app.press_keys(["Down", "Down", "Enter"]).unwrap();
        assert_eq!(render_now(&mut app).sample_rate, 88_200);

        // The choice stays after the device has gone.
        app.set_audio_sample_rate_choice(None).unwrap();
        assert_eq!(render_now(&mut app).sample_rate, 88_200);
        assert_eq!(app.export_sample_rates(), [44_100, 48_000, 88_200, 96_000]);
    }

    #[test]
    fn a_device_faster_than_a_wav_can_be_leaves_its_rate_out() {
        let mut app = App::new_in_memory(Project::demo(), "/virtual/song.json".into()).unwrap();
        app.set_audio_inventory(cadence_core::runtime::AudioInventory {
            active_sample_rate: 768_000,
            ..Default::default()
        });
        assert_eq!(app.effective_audio_sample_rate(0), 768_000);
        assert_eq!(app.export_sample_rates(), [44_100, 48_000, 96_000]);
        assert!(app.preferences_mut().export_sample_rate(768_000).is_err());
        assert!(app.config().validate().is_ok());
    }

    #[test]
    fn a_master_that_went_over_warns_before_a_file_that_would_clip_it() {
        let mut app = App::new_in_memory(Project::demo(), "/virtual/song.json".into()).unwrap();
        let over = AudioSnapshot {
            rack_meters: vec![RackMeter {
                rack: RackRef::Master,
                clipped: true,
                ..RackMeter::default()
            }],
            ..AudioSnapshot::default()
        };
        app.open_file_hub(FileHubTab::Export);
        let warns = |app: &App, snapshot: &AudioSnapshot| {
            let view = app.build_file_hub_view(snapshot).unwrap();
            view.preview.starts_with("Master went over 0 dB")
        };
        assert!(!warns(&app, &AudioSnapshot::default()));
        assert!(warns(&app, &over));
        app.press_keys(["Down", "Down", "Down", "Enter"]).unwrap();
        assert_eq!(app.config().export_depth, WavDepth::Float32);
        assert!(!warns(&app, &over));

        // What stops the render comes first.
        app.press_keys(["Enter", "Up", "Up", "e", "Left", "Esc"])
            .unwrap();
        let view = app.build_file_hub_view(&over).unwrap();
        assert!(view.rows[1].value.starts_with("Active Take"));
        assert_eq!(view.preview, "Record or open a take before rendering");
    }

    #[test]
    fn an_export_says_which_file_clipped_and_how_far_to_turn_it_down() {
        let over = |file: &str, db, samples| Overshoot {
            file: file.into(),
            db,
            samples,
        };
        let mut summary = ExportSummary {
            target: "mix.wav".into(),
            files_written: 1,
            duration_sec: 1.0,
            peak_left_db: -0.2,
            peak_right_db: 2.31,
            rms_db: -9.0,
            over: vec![over("mix.wav", 2.31, 12)],
            format: WavFormat::Pcm24,
            sample_rate: 48_000,
        };
        assert_eq!(summary.headroom(), "clipped by 2.4 dB in 12 samples");

        summary.files_written = 3;
        summary.over = vec![over("01-Kick.wav", 4.0, 9)];
        assert_eq!(summary.headroom(), "clipped by 4.0 dB in 01-Kick.wav");
        summary.over.push(over("02-Bass.wav", 5.2, 3));
        assert_eq!(
            summary.headroom(),
            "clipped by 5.2 dB in 02-Bass.wav, the most of 2 files"
        );
        assert!(summary.clipped());

        summary.format = WavFormat::Float32;
        summary.over.truncate(1);
        assert_eq!(
            summary.headroom(),
            "4.0 dB above full scale in 01-Kick.wav, kept"
        );
        assert!(!summary.clipped());
        summary.over.clear();
        assert_eq!(summary.headroom(), "no clipping");
    }

    #[test]
    fn a_save_dialog_opens_on_the_file_its_row_shows() {
        let mut app = App::new_in_memory(Project::demo(), "/virtual/song.json".into()).unwrap();
        for row in [1, 3, 4, 5] {
            app.open_file_hub(FileHubTab::Save);
            app.press_keys(vec!["Down"; row]).unwrap();
            let typed = app.build_file_hub_view(&Default::default()).unwrap().rows[row]
                .value
                .clone();
            assert_eq!(suggested_file(&mut app), typed);
        }
    }

    #[test]
    fn active_take_uses_a_separate_wav_destination_and_preserves_the_stem_directory() {
        let mut app = App::new_in_memory(Project::demo(), "/virtual/song.json".into()).unwrap();
        app.apply(Action::SetTakeArmed { armed: true }).unwrap();
        app.apply(Action::Play { playing: true }).unwrap();
        app.advance(12);
        app.apply(Action::Stop).unwrap();
        app.open_file_hub(FileHubTab::Export);
        app.press_keys(["e", "Right"]).unwrap();
        let stems = app.build_file_hub_view(&Default::default()).unwrap();
        assert!(stems.rows[4].is_dir);
        assert!(stems.rows[4].value.ends_with("-stems"));
        app.press_keys(["Down", "Left", "Up", "Right", "Esc"])
            .unwrap();
        let take = app.build_file_hub_view(&Default::default()).unwrap();
        assert_eq!(take.rows[0].value, ExportMode::MasterWav.label());
        assert!(take.rows[1].value.contains("Active Take"));
        assert!(!take.rows[4].is_dir);
        assert!(take.rows[4].value.ends_with("-take.wav"));
        assert!(take.rows[5].label.contains("Stereo WAV"));
        assert_eq!(suggested_file(&mut app), take.rows[4].value);
        assert!(app
            .apply_file_dialog_result(
                FileDialogRequest::ExportStemsDir {
                    suggested: "/virtual/export".into()
                },
                "/virtual/export".into()
            )
            .is_err());
        assert!(app
            .plan_export(
                "/virtual/export".into(),
                ExportMode::MasterAndStems,
                ExportScopeKind::ActiveTake,
                1,
                WavFormat::Pcm24,
                48_000
            )
            .is_err());
        app.press_keys(["End"]).unwrap();
        let export = app
            .handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap()
            .export
            .unwrap();
        assert_eq!(export.source, ExportSource::ActiveTake);
        assert_eq!(export.destination.path(), Path::new(&take.rows[4].value));
        app.press_keys(["0", "Down", "e", "Right"]).unwrap();
        let restored = app.build_file_hub_view(&Default::default()).unwrap();
        assert_eq!(restored.rows[0].value, stems.rows[0].value);
        assert_eq!(restored.rows[4].value, stems.rows[4].value);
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
        assert_eq!(app.mode_name(), "FILES");
        assert_eq!(app.overlays().file_hub().unwrap().tab, FileHubTab::Quick);
        let dlg_out = app
            .handle_key(KeyEvent::new(KeyCode::Char('F'), KeyModifiers::SHIFT))
            .unwrap();
        assert_eq!(dlg_out.file_dialog, Some(FileDialogRequest::OpenProject));

        // 2. Switch to Export Audio tab with `5`, enter Export edit mode (`e`), toggle Master+Stems, cycle rate to 96k, render!
        app.press_keys(["5"]).unwrap();
        assert_eq!(app.overlays().file_hub().unwrap().tab, FileHubTab::Export);
        app.press_keys(["e", "Right"]).unwrap(); // Enter Export edit mode and toggle Master+Stems on row 0
        assert_eq!(
            app.overlays().file_hub().unwrap().export_mode(),
            ExportMode::MasterAndStems
        );
        app.press_keys(["Down", "Down"]).unwrap(); // Move to Sample Rate (row 2) while staying in edit mode
        app.press_keys(["Right"]).unwrap(); // 48_000 -> 96_000
        assert_eq!(app.config().export_sample_rate, 96_000);
        app.press_keys(["Down", "Down", "Down"]).unwrap(); // Render Now
        let exp_out = app
            .handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        let req = exp_out.export.expect("expected ExportRequest");
        assert!(matches!(
            req.source,
            ExportSource::Arrangement {
                mode: ExportMode::MasterAndStems,
                ..
            }
        ));
        assert_eq!(req.sample_rate, 96_000);

        // 3. Action::SaveBundle creates portable bundle directory + records recent project!
        let bundle_dir = PathBuf::from("/virtual/studio/export-bundle");
        app.apply(Action::SaveBundle {
            to: Destination::unused(bundle_dir.clone()),
        })
        .unwrap();
        assert!(io.saved_document(bundle_dir.join("project.json")).is_some());
        assert!(!app.config().recent_projects.is_empty());

        // A typed path may start from home.
        io.set_home_dir("/virtual/home");
        app.open_file_hub(FileHubTab::Save);
        app.press_keys(["Down", "Down", "Down", "Down", "e"])
            .unwrap();
        app.press_keys(["Ctrl+u"]).unwrap();
        for c in "~/gear/keys.midi.json".chars() {
            app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
                .unwrap();
        }
        app.press_keys(["Enter", "Enter"]).unwrap();
        assert!(io
            .saved_midi_profile("/virtual/home/gear/keys.midi.json")
            .is_some());

        // 4. Native Finder SaveProjectAs callback saves project and closes modal!
        let save_target = PathBuf::from("/virtual/studio/saved-via-finder.json");
        app.open_file_hub(FileHubTab::Save);
        let request = app
            .press_keys(["F"])
            .unwrap()
            .pop()
            .unwrap()
            .file_dialog
            .unwrap();
        app.apply_file_dialog_result(request, save_target.clone())
            .unwrap();
        assert!(io.saved_document(&save_target).is_some());
        assert_eq!(app.mode_name(), "STUDIO");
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
        let rack = app.project().racks.first().expect("demo rack").clone();
        app.open_rack(RackRef::Rack(rack.id)).unwrap();

        // `Ctrl+Shift+s` opens File Hub Save tab; `Down` × 3 focuses row 3 (Save Active Rack Preset).
        app.press_keys(["Ctrl+Shift+S", "Down", "Down", "Down"])
            .unwrap();
        let expected_path = app
            .doc()
            .asset_base()
            .join("presets")
            .join(format!("{}.preset.json", slugify(&rack.name)));
        {
            let hub = app.overlays().file_hub().expect("FileHub state active");
            assert_eq!(hub.tab, FileHubTab::Save);
            assert_eq!(hub.cursor, 3);
            assert_eq!(PathBuf::from(&hub.preset_path), expected_path);
        }

        // Pressing Enter creates `<asset_base>/presets/` and triggers reload_presets().
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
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
        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
            .unwrap();
        app.press_keys(["q", "f", "e"]).unwrap();
        let pb = app
            .preset_browser_view()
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
        // Make document dirty so any accidental fallthrough to project loading
        // would close FileHub and open a confirmation.
        app.apply(Action::SetTempo { bpm: 133.0 }).unwrap();
        assert!(app.dirty(), "project must be dirty before opening FileHub");

        // 1. Selecting corrupt `.preset.json` inside FileHub Browse tab returns real error & stays in FileHub.
        app.open_file_hub(FileHubTab::Browse);
        let preset_idx = app
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "broken.preset.json")
            .expect("broken.preset.json listed in Browse tab");
        app.overlays_mut().file_hub_mut().unwrap().cursor = preset_idx;
        let err = app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(
            err.is_err(),
            "corrupt .preset.json while dirty must return parse error, before any project confirmation"
        );
        assert_eq!(app.mode_name(), "FILES");
        assert!(
            app.overlays().file_hub().is_some(),
            "FileHub must stay open on corrupt .preset.json"
        );
        assert!(app.dirty());

        // 2. Selecting corrupt `.midi.json` inside FileHub Import tab returns real error & stays in FileHub.
        app.open_file_hub(FileHubTab::Import);
        let midi_idx = app
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "broken.midi.json")
            .expect("broken.midi.json listed in Import tab");
        app.overlays_mut().file_hub_mut().unwrap().cursor = midi_idx;
        let err = app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(
            err.is_err(),
            "corrupt .midi.json while dirty must return parse error, before any project confirmation"
        );
        assert_eq!(app.mode_name(), "FILES");
        assert!(app.overlays().file_hub().is_some());

        // 3. Native Finder `ImportAsset` with corrupt `.preset.json` or `.json` while dirty stays in FileHub.
        let err = app.apply_file_dialog_result(FileDialogRequest::ImportAsset, corrupt_preset);
        assert!(err.is_err());
        assert_eq!(app.mode_name(), "FILES");
        assert!(app.overlays().file_hub().is_some());

        let err = app.apply_file_dialog_result(FileDialogRequest::ImportAsset, corrupt_generic);
        assert!(err.is_err());
        assert_eq!(app.mode_name(), "FILES");
        assert!(app.overlays().file_hub().is_some());
    }

    #[test]
    fn file_hub_midi_profile_auto_closes_on_success_and_stays_open_on_error() {
        let io = Arc::new(MemoryHostIo::new("/virtual/studio"));
        let proj_path = PathBuf::from("/virtual/studio/demo.json");
        let valid_midi = PathBuf::from("/virtual/studio/studio.midi.json");
        let ambig_midi = PathBuf::from("/virtual/studio/controller.json");
        let corrupt_midi = PathBuf::from("/virtual/studio/corrupt.midi.json");

        let profile = cadence_core::midi_map::MidiProfile {
            name: "Studio Rig".into(),
            ..Default::default()
        };
        io.insert_midi_profile(&valid_midi, profile.clone());
        io.insert_midi_profile(&ambig_midi, profile);
        io.insert_file(&corrupt_midi, b"{ corrupt midi profile");

        let mut app = App::new_with_host_io(Project::demo(), proj_path, io).unwrap();

        // 1. Valid `.midi.json` via FileHub Browse tab closes FileHub and installs custom profile.
        app.open_file_hub(FileHubTab::Browse);
        let idx = app
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "studio.midi.json")
            .expect("studio.midi.json listed in Browse tab");
        app.overlays_mut().file_hub_mut().unwrap().cursor = idx;
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .expect("valid .midi.json must load cleanly");
        assert_eq!(app.mode_name(), "STUDIO");
        assert!(
            app.overlays().file_hub().is_none(),
            "FileHub must auto-close after loading a valid .midi.json"
        );
        assert!(app.status().contains("Studio Rig"));
        assert_eq!(
            app.midi().custom_profile().map(|p| p.name.as_str()),
            Some("Studio Rig")
        );

        // 2. Valid `.midi.json` via FileHub Import tab also auto-closes FileHub.
        app.open_file_hub(FileHubTab::Import);
        let imp_idx = app
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "studio.midi.json")
            .expect("studio.midi.json listed in Import tab");
        app.overlays_mut().file_hub_mut().unwrap().cursor = imp_idx;
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .expect("valid .midi.json via Import tab must load cleanly");
        assert_eq!(app.mode_name(), "STUDIO");
        assert!(app.overlays().file_hub().is_none());

        // 3. Ambiguously named `.json` containing a valid MidiProfile via Finder also auto-closes FileHub.
        app.open_file_hub(FileHubTab::Quick);
        app.apply_file_dialog_result(FileDialogRequest::OpenProject, ambig_midi)
            .expect("valid MidiProfile .json via Finder must load cleanly");
        assert_eq!(app.mode_name(), "STUDIO");
        assert!(app.overlays().file_hub().is_none());

        // 4. Corrupt `.midi.json` via FileHub Browse stays in FileHub and surfaces error without clobbering state.
        app.open_file_hub(FileHubTab::Browse);
        let bad_idx = app
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "corrupt.midi.json")
            .expect("corrupt.midi.json listed in Browse tab");
        app.overlays_mut().file_hub_mut().unwrap().cursor = bad_idx;
        let err = app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(err.is_err(), "corrupt .midi.json must surface error");
        assert_eq!(
            app.mode_name(),
            "FILES",
            "FileHub mode must remain active on corrupt .midi.json"
        );
        assert!(
            app.overlays().file_hub().is_some(),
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
            Arc::clone(&io) as Arc<dyn HostIo> as Arc<dyn HostIo>,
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
            let hub = app.overlays().file_hub().unwrap();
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
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.section == "RECENT" && e.label == "song-10.json"));
        app.press_keys(["Esc"]).unwrap(); // clears filter, stays in FileHub
        assert_eq!(app.mode_name(), "FILES");
        app.press_keys([
            crate::KeyStep::text("/gamma"),
            crate::KeyStep::stroke("Enter"),
        ])
        .unwrap();
        assert!(app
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
            let hub = app.overlays().file_hub().unwrap();
            assert_eq!(hub.tab, FileHubTab::Browse);
            assert_eq!(hub.entries[0].kind, FileEntryKind::ParentDir);
            assert_eq!(hub.cursor, 1, "Browse must land on first real child entry");
            assert_eq!(hub.entries[hub.cursor].label, "alpha/");
        }

        // 4. Move to `beta/`, Enter -> lands on `deep/` (index 1); Enter -> lands on `nested.json` (index 1).
        app.press_keys(["Down", "Enter"]).unwrap();
        {
            let hub = app.overlays().file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio/beta"));
            assert_eq!(hub.cursor, 1);
            assert_eq!(hub.entries[hub.cursor].label, "deep/");
        }
        app.press_keys(["Enter"]).unwrap();
        {
            let hub = app.overlays().file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio/beta/deep"));
            assert_eq!(hub.cursor, 1);
            assert_eq!(hub.entries[hub.cursor].label, "nested.json");
        }

        // 5. Backspace restores focus onto `deep/`; Enter on `..` restores focus onto `beta/`!
        app.press_keys(["Backspace"]).unwrap();
        {
            let hub = app.overlays().file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio/beta"));
            assert_eq!(
                hub.entries[hub.cursor].label, "deep/",
                "Backspace must restore cursor onto exited folder"
            );
        }
        app.press_keys(["0", "Enter"]).unwrap(); // index 0 = `.. (Parent Directory)`
        {
            let hub = app.overlays().file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio"));
            assert_eq!(
                hub.entries[hub.cursor].label, "beta/",
                "Enter on .. must restore cursor onto exited folder"
            );
        }

        // 6. Entering an empty folder lands cleanly on `..` (index 0); Backspace restores onto `empty/`.
        app.press_keys(["Down", "Enter"]).unwrap(); // `empty/` is right after `beta/`
        {
            let hub = app.overlays().file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio/empty"));
            assert_eq!(hub.cursor, 0);
            assert_eq!(hub.entries[0].kind, FileEntryKind::ParentDir);
        }
        app.press_keys(["Backspace"]).unwrap();
        assert_eq!(
            app.overlays().file_hub().unwrap().entries[app.overlays().file_hub().unwrap().cursor]
                .label,
            "empty/"
        );

        // 7. `~` jumps to Home directory and `.` jumps back to project directory.
        app.press_keys(["~"]).unwrap();
        {
            let hub = app.overlays().file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/home"));
            assert_eq!(hub.entries[hub.cursor].label, "home-sketch.json");
        }
        app.press_keys(["."]).unwrap();
        {
            let hub = app.overlays().file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio"));
            assert_eq!(hub.entries[hub.cursor].label, "alpha/");
        }

        // 8. Numeric tab shortcuts `1`..=`5` switch cleanly across all 5 tabs.
        app.press_keys(["3"]).unwrap();
        assert_eq!(app.overlays().file_hub().unwrap().tab, FileHubTab::Save);
        app.press_keys(["4"]).unwrap();
        assert_eq!(app.overlays().file_hub().unwrap().tab, FileHubTab::Import);
        app.press_keys(["5"]).unwrap();
        assert_eq!(app.overlays().file_hub().unwrap().tab, FileHubTab::Export);
        app.press_keys(["1"]).unwrap();
        assert_eq!(app.overlays().file_hub().unwrap().tab, FileHubTab::Quick);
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
            Arc::clone(&io) as Arc<dyn HostIo> as Arc<dyn HostIo>,
        )
        .unwrap();

        // Add a Filter effect so Groove Browser can open cleanly.
        let rack_id = app.project().racks[0].id;
        app.apply(Action::AddEffect {
            rack: RackRef::Rack(rack_id),
            kind: "filter".into(),
        })
        .unwrap();
        assert_eq!(app.filter_grooves().len(), 1);
        assert_eq!(app.filter_grooves().preset(0).name, "00 Default Pulse");

        // 1. Action::LoadGrooveBank loads custom bank, updates RT bank & GrooveBrowser source label.
        let out = app
            .apply(Action::LoadGrooveBank {
                path: PathBuf::from("banks/acid_house.grooves.json"),
            })
            .unwrap();
        assert!(out.changed);
        assert_eq!(app.filter_grooves().len(), 2);
        assert_eq!(app.filter_grooves().preset(1).name, "01 Acid Gate");
        assert_eq!(app.session().audio_score().mixer.filter_grooves.len(), 2);

        app.open_groove_browser().unwrap();
        let gb = app.groove_browser_view().expect("GrooveBrowser open");
        assert_eq!(gb.bank_source, "acid_house.grooves.json");
        assert_eq!(gb.total_count, 2);

        // 2. Pressing `o` inside GrooveBrowser closes it cleanly and opens File Hub Import focused on GROOVE bank.
        app.press_keys(["o"]).unwrap();
        assert_eq!(app.mode_name(), "FILES");
        {
            let hub = app.overlays().file_hub().expect("FileHub open after o");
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
        app.apply(Action::ReloadGrooveBank).unwrap();
        assert_eq!(app.filter_grooves().len(), 1);
        assert_eq!(app.filter_grooves().preset(0).name, "00 Default Pulse");

        // 4. Opening File Hub groove bank picker -> navigating Browse -> banks/acid_house.grooves.json auto-closes.
        app.open_file_hub_for_groove_bank_load();
        assert_eq!(app.mode_name(), "FILES");
        app.press_keys(["2"]).unwrap(); // Browse tab
        let banks_idx = app
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "banks/")
            .expect("banks/ folder listed");
        app.overlays_mut().file_hub_mut().unwrap().cursor = banks_idx;
        app.press_keys(["Enter"]).unwrap(); // enters banks/, lands on acid_house.grooves.json
        assert_eq!(
            app.overlays().file_hub().unwrap().entries[app.overlays().file_hub().unwrap().cursor]
                .kind,
            FileEntryKind::FilterGrooveBank
        );
        app.press_keys(["Enter"]).unwrap(); // loads & auto-closes
        assert_eq!(app.mode_name(), "STUDIO");
        assert!(app.overlays().file_hub().is_none());
        assert_eq!(app.filter_grooves().len(), 2);

        // 5. Ambiguously named `.json` groove bank via Finder (`OpenProject` & `ImportAsset`) loads & closes cleanly.
        app.open_file_hub(FileHubTab::Import);
        app.apply_file_dialog_result(
            FileDialogRequest::ImportAsset,
            PathBuf::from("/virtual/studio/custom_grooves.json"),
        )
        .unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert!(app.overlays().file_hub().is_none());
        assert_eq!(app.filter_grooves().preset(5).name, "05 Weird Polyrhythm");

        // 6. Corrupt explicit `*.grooves.json` while project is dirty returns Err, stays in FileHub (without prompting for a project),
        //    and preserves the active bank.
        app.apply(Action::SetTempo { bpm: 131.0 }).unwrap();
        assert!(app.dirty());
        app.open_file_hub(FileHubTab::Browse);
        let bad_idx = app
            .overlays()
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "broken.grooves.json")
            .expect("broken.grooves.json listed");
        app.overlays_mut().file_hub_mut().unwrap().cursor = bad_idx;
        let err = app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(err.is_err());
        assert_eq!(app.mode_name(), "FILES");
        assert!(app.overlays().file_hub().is_some());
        assert_eq!(
            app.filter_grooves().preset(5).name,
            "05 Weird Polyrhythm",
            "failed groove bank load must preserve previous bank"
        );
    }

    #[test]
    fn file_hub_rejects_ctrl_alt_leaks_and_handles_export_edit_before_tab_switch() {
        let mut app = App::new_in_memory(Project::demo(), "/virtual/song.json".into()).unwrap();

        // 1. Save path edit rejects Ctrl+s / Ctrl+a / Alt+z instead of typing characters.
        app.open_file_hub(FileHubTab::Save);
        app.press_keys(["Down", "e"]).unwrap();
        let orig_path = app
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
            app.handle_key(ev).unwrap();
        }
        assert_eq!(
            app.overlays().file_hub().unwrap().editing_field.as_deref(),
            Some(orig_path.as_str()),
            "Ctrl/Alt chords must never type characters into FileHub path editor"
        );
        app.press_keys(["Esc"]).unwrap();

        // 2. Unhandled Ctrl+1..5 does not switch FileHub tabs.
        assert_eq!(app.overlays().file_hub().unwrap().tab, FileHubTab::Save);
        app.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::CONTROL))
            .unwrap();
        assert_eq!(app.overlays().file_hub().unwrap().tab, FileHubTab::Save);

        // 3. Export edit sub-mode handles keys BEFORE global tab-switching keys (`1`, `2`).
        app.press_keys(["5"]).unwrap();
        assert_eq!(app.overlays().file_hub().unwrap().tab, FileHubTab::Export);
        app.press_keys(["e"]).unwrap();
        assert!(app.overlays().file_hub().unwrap().editing_export);
        for key in [KeyCode::Char('1'), KeyCode::Char('2')] {
            app.handle_key(KeyEvent::new(key, KeyModifiers::NONE))
                .unwrap();
            assert_eq!(
                app.overlays().file_hub().unwrap().tab,
                FileHubTab::Export,
                "Export edit mode must not switch tabs on {key:?}"
            );
            assert!(app.overlays().file_hub().unwrap().editing_export);
        }
        app.press_keys(["Esc"]).unwrap();
        assert!(!app.overlays().file_hub().unwrap().editing_export);
        assert_eq!(app.overlays().file_hub().unwrap().tab, FileHubTab::Export);
    }
}
