//! Tabbed Project & File Hub (`Ctrl+F`, `Ctrl+Shift+O`, `Ctrl+Shift+S`, `Ctrl+Shift+E`):
//! Quick Open (New/Recent/Examples/Takes), dedicated Browse directory manager,
//! Save & Portable Bundle exporter, `.rbs` & Preset importer, and Master / Per-Channel
//! Stems WAV exporter — 100% pure data (native OS dialogs stay behind `HostBridge` via
//! `FileDialogRequest`).
mod actions;
mod browse;

use crate::*;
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
            Self::MasterAndStems => "Master + Per-Channel Stems",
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

/// Request from `cadence-app` for the GUI host to open a native OS Finder / file dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileDialogRequest {
    OpenProject,
    SaveProjectAs { default_name: String },
    SaveBundleDir,
    SaveInstrumentPreset { default_name: String },
    SaveMidiProfile { default_name: String },
    SaveTake { default_name: String },
    ImportAsset,
    ExportWav { default_name: String },
    ExportStemsDir,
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
    pub peak_left_db: f64,
    pub peak_right_db: f64,
    pub rms_db: f64,
    pub clips: u64,
    pub sample_rate: u32,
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
    InstrumentPreset,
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
            Self::Example => "DEMO",
            Self::Take => "TAKE",
            Self::ExternalImport(badge) => badge,
            Self::InstrumentPreset => "PRESET",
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

#[derive(Clone, Debug, Default)]
pub(crate) struct FileHubState {
    pub tab: FileHubTab,
    pub dir: PathBuf,
    pub entries: Vec<FileHubEntry>,
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub query: String,
    pub searching: bool,
    pub editing_field: Option<String>,
    pub editing_export: bool,
    pub save_as_path: String,
    pub bundle_dir: String,
    pub preset_path: String,
    pub midi_profile_path: String,
    pub take_path: String,
    pub export_mode: ExportMode,
    pub export_scope: ExportScopeKind,
    pub export_custom_bars: u32,
    pub export_sample_rate: u32,
    pub export_dest: String,
    pub preview_cache: HashMap<PathBuf, String>,
}

impl FileHubState {
    pub(crate) fn row_count(&self) -> usize {
        match self.tab {
            FileHubTab::Quick | FileHubTab::Browse | FileHubTab::Import => self.entries.len(),
            FileHubTab::Save => 6,
            FileHubTab::Export => 5,
        }
    }

    pub(super) fn toggle_export_mode(&mut self, title: &str) {
        self.export_mode = self.export_mode.toggle();
        let slug = slugify(title);
        self.export_dest = match self.export_mode {
            ExportMode::MasterWav => self.dir.join(format!("{slug}.wav")).display().to_string(),
            ExportMode::MasterAndStems => {
                self.dir.join(format!("{slug}-stems")).display().to_string()
            }
        };
    }

    pub(super) fn cycle_export_sample_rate(&mut self, dir: isize) {
        let idx = SAMPLE_RATES
            .iter()
            .position(|&sr| sr == self.export_sample_rate)
            .unwrap_or(1) as isize;
        self.export_sample_rate =
            SAMPLE_RATES[(idx + dir).rem_euclid(SAMPLE_RATES.len() as isize) as usize];
    }
}

pub(super) const SAMPLE_RATES: [u32; 3] = [44_100, 48_000, 96_000];

pub(super) fn slugify(title: &str) -> String {
    crate::slugify(title, "cadence-song", None)
}

impl App {
    /// Open the tabbed GPU File Hub modal directly onto `tab`.
    pub fn open_file_hub(&mut self, tab: FileHubTab) {
        let slug = slugify(&self.doc.project().title);
        let dir = self.doc.asset_base().clone();
        let save_as_path = if self.doc.is_untitled() {
            dir.join(format!("{slug}.json")).display().to_string()
        } else {
            self.doc.save_path().display().to_string()
        };
        let bundle_dir = dir.join(format!("{slug}-bundle")).display().to_string();
        let preset_name = self
            .active_instrument()
            .or(self.selected_instrument)
            .and_then(|id| self.instrument(id))
            .map(|i| slugify(&i.name))
            .unwrap_or_else(|| "instrument".into());
        let preset_path = dir
            .join("presets")
            .join(format!("{preset_name}.preset.json"))
            .display()
            .to_string();
        let midi_profile_path = self
            .config
            .midi_profile_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| {
                dir.join(format!("{}.midi.json", self.active_midi_profile().id))
                    .display()
                    .to_string()
            });
        let take_path = dir
            .join("takes")
            .join(format!("{slug}.take.jsonl"))
            .display()
            .to_string();
        let export_dest = dir.join(format!("{slug}.wav")).display().to_string();
        let export_custom_bars = self.doc.project().bars as u32;

        let mut state = FileHubState {
            tab,
            dir,
            entries: Vec::new(),
            cursor: 0,
            scroll_offset: None,
            query: String::new(),
            searching: false,
            editing_field: None,
            editing_export: false,
            save_as_path,
            bundle_dir,
            preset_path,
            midi_profile_path,
            take_path,
            export_mode: ExportMode::MasterWav,
            export_scope: ExportScopeKind::FullSong,
            export_custom_bars,
            export_sample_rate: 48_000,
            export_dest,
            preview_cache: HashMap::new(),
        };
        self.refresh_file_hub_entries(&mut state);
        if tab == FileHubTab::Browse {
            state.cursor = browse::first_dir_entry_cursor(&state.entries);
            self.warm_file_hub_preview(&mut state);
        }
        self.open_sheet_overlay(ActiveOverlay::FileHub(Box::new(state)));
        self.status = format!(
            "File Hub · {} · ←/→ or Tab switch · F native Finder · Esc close",
            tab.label()
        );
    }

    /// Switch active File Hub tab cleanly, clearing any search filter and setting
    /// the initial cursor (`Browse` lands on the first child entry rather than `..`).
    pub(super) fn switch_file_hub_tab(&self, hub: &mut FileHubState, tab: FileHubTab) {
        hub.tab = tab;
        hub.query.clear();
        hub.searching = false;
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
        if let Some(mut hub) = self.overlays.take_file_hub() {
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
        self.status = "File Hub · Load Take · Enter opens · F native Finder · Esc close".into();
    }

    /// Open File Hub on the Save tab pre-positioned on `Save Active Live Take`.
    pub fn open_file_hub_for_take_save(&mut self) {
        self.open_file_hub(FileHubTab::Save);
        if let Some(hub) = self.overlays.file_hub_mut() {
            hub.cursor = 5;
        }
        self.status = "File Hub · Save Take As · Click or Enter write · F Finder".into();
    }

    /// Open File Hub on the Import tab focused on discovered Filter Groove Banks when present.
    pub fn open_file_hub_for_groove_bank_load(&mut self) {
        self.open_file_hub(FileHubTab::Import);
        if let Some(mut hub) = self.overlays.take_file_hub() {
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
        self.status =
            "File Hub · Load Filter Groove Bank (.json) · Enter loads · F native Finder · Esc close"
                .into();
    }

    /// Open File Hub on the Import tab focused on `.midi.json` custom profiles when present.
    pub fn open_file_hub_for_midi_profile_load(&mut self) {
        self.open_file_hub(FileHubTab::Import);
        if let Some(mut hub) = self.overlays.take_file_hub() {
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
        self.status =
            "File Hub · Load MIDI Profile (.midi.json) · Enter loads · F native Finder · Esc close"
                .into();
    }

    /// Open File Hub on the Save tab pre-positioned on `Save Active MIDI Profile`.
    pub fn open_file_hub_for_midi_profile_save(&mut self) {
        self.open_file_hub(FileHubTab::Save);
        if let Some(hub) = self.overlays.file_hub_mut() {
            hub.cursor = 4;
        }
        self.status =
            "File Hub · Save Active MIDI Profile · Click or Enter write · F Finder".into();
    }

    pub fn record_export_summary(&mut self, summary: ExportSummary) {
        self.status = format!(
            "Exported {} ({} file{}, {:.1}s · peak {:+.1}/{:+.1} dBFS · {} clips)",
            summary.target,
            summary.files_written,
            if summary.files_written == 1 { "" } else { "s" },
            summary.duration_sec,
            summary.peak_left_db,
            summary.peak_right_db,
            summary.clips
        );
        self.last_export_summary = Some(summary);
    }

    pub(crate) fn handle_file_hub(&mut self, key: KeyEvent) -> Result<Outcome> {
        let Some(slot) = self.overlays.file_hub_mut() else {
            return Ok(Outcome::default());
        };
        let mut hub = std::mem::take(slot);
        let result = self.handle_file_hub_inner(&mut hub, key);
        // Restore FileHub state onto its active stack slot (including when Confirm is stacked on top
        // or when an inner operation returns Err); if FileHub was explicitly popped, drop `hub`.
        if let Some(slot) = self.overlays.any_file_hub_mut() {
            *slot = hub;
        }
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
                    match (hub.tab, hub.cursor) {
                        (FileHubTab::Save, 1) => hub.save_as_path = buf,
                        (FileHubTab::Save, 2) => hub.bundle_dir = buf,
                        (FileHubTab::Save, 3) => hub.preset_path = buf,
                        (FileHubTab::Save, 4) => hub.midi_profile_path = buf,
                        (FileHubTab::Save, 5) => hub.take_path = buf,
                        (FileHubTab::Export, 3) => hub.export_dest = buf,
                        _ => {}
                    }
                    self.status = "Path updated · press Enter again to run".into();
                    return Ok(Outcome::default());
                }
                KeyCode::Backspace => {
                    buf.pop();
                    hub.editing_field = Some(buf);
                    return Ok(Outcome::default());
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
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

        // 2. Live search filter on Quick / Browse / Import tabs.
        if hub.searching {
            if key.modifiers.contains(KeyModifiers::ALT)
                || (key.modifiers.contains(KeyModifiers::CONTROL) && key.code != KeyCode::Char('u'))
            {
                return Ok(Outcome::default());
            }
            match key.code {
                KeyCode::Esc => {
                    hub.searching = false;
                    hub.query.clear();
                    self.refresh_file_hub_entries(hub);
                    hub.cursor = if hub.tab == FileHubTab::Browse {
                        browse::first_dir_entry_cursor(&hub.entries)
                    } else {
                        0
                    };
                    self.warm_file_hub_preview(hub);
                    return Ok(Outcome::default());
                }
                KeyCode::Enter | KeyCode::Tab => {
                    hub.searching = false;
                    return Ok(Outcome::default());
                }
                KeyCode::Down => {
                    if !hub.entries.is_empty() {
                        hub.cursor = (hub.cursor + 1).min(hub.entries.len() - 1);
                        self.warm_file_hub_preview(hub);
                    }
                    return Ok(Outcome::default());
                }
                KeyCode::Up => {
                    hub.cursor = hub.cursor.saturating_sub(1);
                    self.warm_file_hub_preview(hub);
                    return Ok(Outcome::default());
                }
                KeyCode::Backspace => {
                    hub.query.pop();
                    hub.cursor = 0;
                    self.refresh_file_hub_entries(hub);
                    if hub.query.is_empty() && hub.tab == FileHubTab::Browse {
                        hub.cursor = browse::first_dir_entry_cursor(&hub.entries);
                        self.warm_file_hub_preview(hub);
                    }
                    return Ok(Outcome::default());
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    hub.query.clear();
                    hub.cursor = 0;
                    self.refresh_file_hub_entries(hub);
                    if hub.tab == FileHubTab::Browse {
                        hub.cursor = browse::first_dir_entry_cursor(&hub.entries);
                        self.warm_file_hub_preview(hub);
                    }
                    return Ok(Outcome::default());
                }
                KeyCode::Char(c)
                    if !c.is_control()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && hub.query.len() < 64 =>
                {
                    hub.query.push(c);
                    hub.cursor = 0;
                    self.refresh_file_hub_entries(hub);
                    return Ok(Outcome::default());
                }
                _ => {
                    return Ok(Outcome::default());
                }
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
                self.status = "File Hub · Export browse".into();
                return Ok(Outcome::default());
            }
            if key.code == KeyCode::Char(' ') && key.kind != KeyEventKind::Repeat {
                return self.apply(Action::Play {
                    playing: !self.live.playing,
                });
            }
            return self.handle_file_hub_export_key(hub, key);
        }

        // 3. Global File Hub keys: Esc clears active filter first then closes, H/L / Tab / 1-5 switch tabs,
        //    Space toggles transport, 0/$/G/End/PgUp/PgDn navigate rows, F native OS Finder.
        let max_row = hub.row_count().saturating_sub(1);
        match key.code {
            KeyCode::Esc => {
                if !hub.query.is_empty() {
                    hub.query.clear();
                    self.refresh_file_hub_entries(hub);
                    hub.cursor = if hub.tab == FileHubTab::Browse {
                        browse::first_dir_entry_cursor(&hub.entries)
                    } else {
                        0
                    };
                    self.warm_file_hub_preview(hub);
                    return Ok(Outcome::default());
                }
                self.pending_confirm_action = None;
                self.close_modal();
                return Ok(Outcome::default());
            }
            KeyCode::Char(' ') if key.kind != KeyEventKind::Repeat => {
                return self.apply(Action::Play {
                    playing: !self.live.playing,
                });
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
            KeyCode::Tab => {
                let next = hub.tab.cycle(1);
                self.switch_file_hub_tab(hub, next);
                return Ok(Outcome::default());
            }
            KeyCode::BackTab => {
                let prev = hub.tab.cycle(-1);
                self.switch_file_hub_tab(hub, prev);
                return Ok(Outcome::default());
            }
            KeyCode::Char(c @ '1'..='5') => {
                let next = FileHubTab::ALL[(c as u8 - b'1') as usize];
                self.switch_file_hub_tab(hub, next);
                return Ok(Outcome::default());
            }
            KeyCode::Char('F') => {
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

    #[test]
    fn file_hub_tabs_stems_export_and_native_dialog_handoff_work() {
        let dir = tempfile::tempdir().unwrap();
        let proj_path = dir.path().join("demo.json");
        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&proj_path));
        let mut app = App::new_with_library(Project::demo(), proj_path.clone(), lib).unwrap();

        // 1. `Ctrl+f` opens File Hub on Quick Open tab; `F` emits native OpenProject dialog request!
        app.press_keys(["Ctrl+f"]).unwrap();
        assert_eq!(app.mode_name(), "FILES");
        assert_eq!(app.overlays.file_hub().unwrap().tab, FileHubTab::Quick);
        let dlg_out = app
            .handle_key(KeyEvent::new(KeyCode::Char('F'), KeyModifiers::SHIFT))
            .unwrap();
        assert_eq!(dlg_out.file_dialog, Some(FileDialogRequest::OpenProject));

        // 2. Switch to Export Audio tab with `5`, enter Export edit mode (`e`), toggle Master+Stems, cycle rate to 96k, render!
        app.press_keys(["5"]).unwrap();
        assert_eq!(app.overlays.file_hub().unwrap().tab, FileHubTab::Export);
        app.press_keys(["e", "Right"]).unwrap(); // Enter Export edit mode and toggle Master+Stems on row 0
        assert_eq!(
            app.overlays.file_hub().unwrap().export_mode,
            ExportMode::MasterAndStems
        );
        app.press_keys(["Down", "Down"]).unwrap(); // Move to Sample Rate (row 2) while staying in edit mode
        app.press_keys(["Right"]).unwrap(); // 48_000 -> 96_000
        assert_eq!(app.overlays.file_hub().unwrap().export_sample_rate, 96_000);
        app.press_keys(["Down", "Down"]).unwrap(); // Move to Render Now (row 4)
        let exp_out = app
            .handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        let req = exp_out.export.expect("expected ExportRequest");
        assert_eq!(req.mode, ExportMode::MasterAndStems);
        assert_eq!(req.sample_rate, 96_000);

        // 3. Action::SaveBundle creates portable bundle directory + records recent project!
        let bundle_dir = dir.path().join("export-bundle");
        app.apply(Action::SaveBundle {
            dir: bundle_dir.clone(),
        })
        .unwrap();
        assert!(bundle_dir.join("project.json").is_file());
        assert!(!app.config.recent_projects.is_empty());

        // 4. Native Finder SaveProjectAs callback saves project and closes modal!
        let save_target = dir.path().join("saved-via-finder.json");
        app.apply_file_dialog_result(
            FileDialogRequest::SaveProjectAs {
                default_name: "demo.json".into(),
            },
            save_target.clone(),
        )
        .unwrap();
        assert!(save_target.is_file());
        assert_eq!(app.mode_name(), "STUDIO");
    }

    #[test]
    fn file_hub_save_preset_defaults_to_presets_subdir_creates_dir_and_appears_in_preset_browser() {
        let dir = tempfile::tempdir().unwrap();
        let proj_path = dir.path().join("demo.json");
        let presets_dir = dir.path().join("presets");
        assert!(
            !presets_dir.exists(),
            "presets/ subdir should not pre-exist before saving"
        );

        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&proj_path));
        let mut app = App::new_with_library(Project::demo(), proj_path, lib).unwrap();
        let inst = app
            .project()
            .instruments
            .first()
            .expect("demo instrument")
            .clone();
        app.open_instrument(inst.id).unwrap();

        // `Ctrl+Shift+s` opens File Hub Save tab; `Down` × 3 focuses row 3 (Save Active Instrument Preset).
        app.press_keys(["Ctrl+Shift+S", "Down", "Down", "Down"])
            .unwrap();
        let expected_path = app
            .doc
            .asset_base()
            .join("presets")
            .join(format!("{}.preset.json", slugify(&inst.name)));
        {
            let hub = app.overlays.file_hub().expect("FileHub state active");
            assert_eq!(hub.tab, FileHubTab::Save);
            assert_eq!(hub.cursor, 3);
            assert_eq!(PathBuf::from(&hub.preset_path), expected_path);
        }

        // Pressing Enter creates `<asset_base>/presets/` via write_atomic and triggers reload_presets().
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .unwrap();
        assert!(
            presets_dir.is_dir(),
            "save_active_instrument_preset must create missing presets/ parent directory"
        );
        assert!(
            expected_path.is_file(),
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
            pb.items.iter().any(|item| item.name == inst.name),
            "newly saved preset '{}' must immediately appear in Preset Browser; got {:?}",
            inst.name,
            pb.items.iter().map(|i| &i.name).collect::<Vec<_>>()
        );
    }

    #[test]
    fn corrupt_preset_and_midi_while_dirty_keep_file_hub_open_without_confirm() {
        let dir = tempfile::tempdir().unwrap();
        let proj_path = dir.path().join("demo.json");
        let corrupt_preset = dir.path().join("broken.preset.json");
        let corrupt_midi = dir.path().join("broken.midi.json");
        let corrupt_generic = dir.path().join("broken.json");
        std::fs::write(&corrupt_preset, b"{ not valid preset json").unwrap();
        std::fs::write(&corrupt_midi, b"{ not valid midi json").unwrap();
        std::fs::write(&corrupt_generic, b"{ not valid json").unwrap();

        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&proj_path));
        let mut app = App::new_with_library(Project::demo(), proj_path, lib).unwrap();
        // Make document dirty so any accidental fallthrough to `load_or_confirm_project`
        // would close FileHub and open `ActiveOverlay::Confirm(ConfirmAction::Open(_))`.
        app.apply(Action::SetTempo { bpm: 133.0 }).unwrap();
        assert!(app.dirty(), "project must be dirty before opening FileHub");

        // 1. Selecting corrupt `.preset.json` inside FileHub Browse tab returns real error & stays in FileHub.
        app.open_file_hub(FileHubTab::Browse);
        let preset_idx = app
            .overlays
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "broken.preset.json")
            .expect("broken.preset.json listed in Browse tab");
        app.overlays.file_hub_mut().unwrap().cursor = preset_idx;
        let err = app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(
            err.is_err(),
            "corrupt .preset.json while dirty must return parse error, not ConfirmAction::Open"
        );
        assert_eq!(app.mode_name(), "FILES");
        assert!(
            app.overlays.file_hub().is_some(),
            "FileHub must stay open on corrupt .preset.json"
        );
        assert!(app.dirty());

        // 2. Selecting corrupt `.midi.json` inside FileHub Import tab returns real error & stays in FileHub.
        app.open_file_hub(FileHubTab::Import);
        let midi_idx = app
            .overlays
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "broken.midi.json")
            .expect("broken.midi.json listed in Import tab");
        app.overlays.file_hub_mut().unwrap().cursor = midi_idx;
        let err = app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(
            err.is_err(),
            "corrupt .midi.json while dirty must return parse error, not ConfirmAction::Open"
        );
        assert_eq!(app.mode_name(), "FILES");
        assert!(app.overlays.file_hub().is_some());

        // 3. Native Finder `ImportAsset` with corrupt `.preset.json` or `.json` while dirty stays in FileHub.
        let err = app.apply_file_dialog_result(FileDialogRequest::ImportAsset, corrupt_preset);
        assert!(err.is_err());
        assert_eq!(app.mode_name(), "FILES");
        assert!(app.overlays.file_hub().is_some());

        let err = app.apply_file_dialog_result(FileDialogRequest::ImportAsset, corrupt_generic);
        assert!(err.is_err());
        assert_eq!(app.mode_name(), "FILES");
        assert!(app.overlays.file_hub().is_some());
    }

    #[test]
    fn file_hub_midi_profile_auto_closes_on_success_and_stays_open_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let proj_path = dir.path().join("demo.json");
        let valid_midi = dir.path().join("studio.midi.json");
        let ambig_midi = dir.path().join("controller.json");
        let corrupt_midi = dir.path().join("corrupt.midi.json");

        let mut profile = cadence_core::midi_map::MidiProfile::by_id("minilab3_daw");
        profile.name = "Studio Rig".into();
        let profile_bytes = profile.to_json_bytes().unwrap();
        std::fs::write(&valid_midi, &profile_bytes).unwrap();
        std::fs::write(&ambig_midi, &profile_bytes).unwrap();
        std::fs::write(&corrupt_midi, b"{ corrupt midi profile").unwrap();

        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&proj_path));
        let mut app = App::new_with_library(Project::demo(), proj_path, lib).unwrap();

        // 1. Valid `.midi.json` via FileHub Browse tab closes FileHub and installs custom profile.
        app.open_file_hub(FileHubTab::Browse);
        let idx = app
            .overlays
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "studio.midi.json")
            .expect("studio.midi.json listed in Browse tab");
        app.overlays.file_hub_mut().unwrap().cursor = idx;
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .expect("valid .midi.json must load cleanly");
        assert_eq!(app.mode_name(), "STUDIO");
        assert!(
            app.overlays.file_hub().is_none(),
            "FileHub must auto-close after loading a valid .midi.json"
        );
        assert!(app.status.contains("Studio Rig"));
        assert_eq!(
            app.midi.custom_profile.as_ref().map(|p| p.name.as_str()),
            Some("Studio Rig")
        );

        // 2. Valid `.midi.json` via FileHub Import tab also auto-closes FileHub.
        app.open_file_hub(FileHubTab::Import);
        let imp_idx = app
            .overlays
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "studio.midi.json")
            .expect("studio.midi.json listed in Import tab");
        app.overlays.file_hub_mut().unwrap().cursor = imp_idx;
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            .expect("valid .midi.json via Import tab must load cleanly");
        assert_eq!(app.mode_name(), "STUDIO");
        assert!(app.overlays.file_hub().is_none());

        // 3. Ambiguously named `.json` containing a valid MidiProfile via Finder also auto-closes FileHub.
        app.open_file_hub(FileHubTab::Quick);
        app.apply_file_dialog_result(FileDialogRequest::OpenProject, ambig_midi)
            .expect("valid MidiProfile .json via Finder must load cleanly");
        assert_eq!(app.mode_name(), "STUDIO");
        assert!(app.overlays.file_hub().is_none());

        // 4. Corrupt `.midi.json` via FileHub Browse stays in FileHub and surfaces error without clobbering state.
        app.open_file_hub(FileHubTab::Browse);
        let bad_idx = app
            .overlays
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "corrupt.midi.json")
            .expect("corrupt.midi.json listed in Browse tab");
        app.overlays.file_hub_mut().unwrap().cursor = bad_idx;
        let err = app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(err.is_err(), "corrupt .midi.json must surface error");
        assert_eq!(
            app.mode_name(),
            "FILES",
            "FileHub mode must remain active on corrupt .midi.json"
        );
        assert!(
            app.overlays.file_hub().is_some(),
            "FileHub overlay must stay open on corrupt .midi.json"
        );
        assert_eq!(
            app.midi.custom_profile.as_ref().map(|p| p.name.as_str()),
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
            Arc::clone(&io) as Arc<dyn HostIo>,
        )
        .unwrap();
        app.config.recent_projects = recent_paths;

        // 1. `Ctrl+f` opens Quick Open: zero directory clutter, capped at 8 RECENT entries.
        app.press_keys(["Ctrl+f"]).unwrap();
        {
            let hub = app.overlays.file_hub().unwrap();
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
            .overlays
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
            .overlays
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.section == "CURRENT FOLDER" && e.label == "gamma.json"));
        app.press_keys(["Esc"]).unwrap();

        // 3. `2` switches to dedicated Browse tab; cursor lands on first child (`alpha/`), NOT `..`.
        app.press_keys(["2"]).unwrap();
        {
            let hub = app.overlays.file_hub().unwrap();
            assert_eq!(hub.tab, FileHubTab::Browse);
            assert_eq!(hub.entries[0].kind, FileEntryKind::ParentDir);
            assert_eq!(hub.cursor, 1, "Browse must land on first real child entry");
            assert_eq!(hub.entries[hub.cursor].label, "alpha/");
        }

        // 4. Move to `beta/`, Enter -> lands on `deep/` (index 1); Enter -> lands on `nested.json` (index 1).
        app.press_keys(["Down", "Enter"]).unwrap();
        {
            let hub = app.overlays.file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio/beta"));
            assert_eq!(hub.cursor, 1);
            assert_eq!(hub.entries[hub.cursor].label, "deep/");
        }
        app.press_keys(["Enter"]).unwrap();
        {
            let hub = app.overlays.file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio/beta/deep"));
            assert_eq!(hub.cursor, 1);
            assert_eq!(hub.entries[hub.cursor].label, "nested.json");
        }

        // 5. Backspace restores focus onto `deep/`; Enter on `..` restores focus onto `beta/`!
        app.press_keys(["Backspace"]).unwrap();
        {
            let hub = app.overlays.file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio/beta"));
            assert_eq!(
                hub.entries[hub.cursor].label, "deep/",
                "Backspace must restore cursor onto exited folder"
            );
        }
        app.press_keys(["0", "Enter"]).unwrap(); // index 0 = `.. (Parent Directory)`
        {
            let hub = app.overlays.file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio"));
            assert_eq!(
                hub.entries[hub.cursor].label, "beta/",
                "Enter on .. must restore cursor onto exited folder"
            );
        }

        // 6. Entering an empty folder lands cleanly on `..` (index 0); Backspace restores onto `empty/`.
        app.press_keys(["Down", "Enter"]).unwrap(); // `empty/` is right after `beta/`
        {
            let hub = app.overlays.file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio/empty"));
            assert_eq!(hub.cursor, 0);
            assert_eq!(hub.entries[0].kind, FileEntryKind::ParentDir);
        }
        app.press_keys(["Backspace"]).unwrap();
        assert_eq!(
            app.overlays.file_hub().unwrap().entries[app.overlays.file_hub().unwrap().cursor].label,
            "empty/"
        );

        // 7. `~` jumps to Home directory and `.` jumps back to project directory.
        app.press_keys(["~"]).unwrap();
        {
            let hub = app.overlays.file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/home"));
            assert_eq!(hub.entries[hub.cursor].label, "home-sketch.json");
        }
        app.press_keys(["."]).unwrap();
        {
            let hub = app.overlays.file_hub().unwrap();
            assert_eq!(hub.dir, PathBuf::from("/virtual/studio"));
            assert_eq!(hub.entries[hub.cursor].label, "alpha/");
        }

        // 8. Numeric tab shortcuts `1`..=`5` switch cleanly across all 5 tabs.
        app.press_keys(["3"]).unwrap();
        assert_eq!(app.overlays.file_hub().unwrap().tab, FileHubTab::Save);
        app.press_keys(["4"]).unwrap();
        assert_eq!(app.overlays.file_hub().unwrap().tab, FileHubTab::Import);
        app.press_keys(["5"]).unwrap();
        assert_eq!(app.overlays.file_hub().unwrap().tab, FileHubTab::Export);
        app.press_keys(["1"]).unwrap();
        assert_eq!(app.overlays.file_hub().unwrap().tab, FileHubTab::Quick);
    }

    #[test]
    fn filter_groove_bank_picker_file_hub_and_command_loader() {
        use cadence_core::filter_patterns::{FilterEnvPreset, FilterGrooveCatalog};

        let make_bank = |grooves: Vec<FilterEnvPreset>| -> Vec<u8> {
            FilterGrooveCatalog::serialize_grooves(&grooves).unwrap()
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
        io.insert_file(
            "/virtual/studio/presets/filter_grooves.json",
            make_bank(vec![preset(0, "00 Default Pulse")]),
        );
        io.insert_file(
            "/virtual/studio/banks/acid_house.grooves.json",
            make_bank(vec![preset(0, "00 Acid Surge"), preset(1, "01 Acid Gate")]),
        );
        io.insert_file(
            "/virtual/studio/custom_grooves.json",
            make_bank(vec![preset(5, "05 Weird Polyrhythm")]),
        );
        io.insert_file("/virtual/studio/broken.grooves.json", b"{ broken bank");

        let mut app = App::new_with_host_io(
            Project::demo(),
            PathBuf::from("/virtual/studio/session.json"),
            Arc::clone(&io) as Arc<dyn HostIo>,
        )
        .unwrap();

        // Add a Filter effect so Groove Browser can open cleanly.
        let ch_id = app.project().mixer.channels[0].id;
        app.apply(Action::AddEffect {
            channel: ChannelRef::Channel(ch_id),
            kind: "filter".into(),
        })
        .unwrap();
        assert_eq!(app.assets.filter_grooves.len(), 1);
        assert_eq!(app.assets.filter_grooves.preset(0).name, "00 Default Pulse");

        // 1. Action::LoadGrooveBank loads custom bank, updates RT bank & GrooveBrowser source label.
        let out = app
            .apply(Action::LoadGrooveBank {
                path: PathBuf::from("banks/acid_house.grooves.json"),
            })
            .unwrap();
        assert!(out.changed);
        assert_eq!(app.assets.filter_grooves.len(), 2);
        assert_eq!(app.assets.filter_grooves.preset(1).name, "01 Acid Gate");
        assert_eq!(app.audio_score.mixer.filter_grooves.len(), 2);

        app.open_groove_browser().unwrap();
        let gb = app.groove_browser_view().expect("GrooveBrowser open");
        assert_eq!(gb.bank_source, "acid_house.grooves.json");
        assert_eq!(gb.total_count, 2);

        // 2. Pressing `o` inside GrooveBrowser closes it cleanly and opens File Hub Import focused on GROOVE bank.
        app.press_keys(["o"]).unwrap();
        assert_eq!(app.mode_name(), "FILES");
        {
            let hub = app.overlays.file_hub().expect("FileHub open after o");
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
        assert_eq!(app.assets.filter_grooves.len(), 1);
        assert_eq!(app.assets.filter_grooves.preset(0).name, "00 Default Pulse");

        // 4. Opening File Hub groove bank picker -> navigating Browse -> banks/acid_house.grooves.json auto-closes.
        app.open_file_hub_for_groove_bank_load();
        assert_eq!(app.mode_name(), "FILES");
        app.press_keys(["2"]).unwrap(); // Browse tab
        let banks_idx = app
            .overlays
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "banks/")
            .expect("banks/ folder listed");
        app.overlays.file_hub_mut().unwrap().cursor = banks_idx;
        app.press_keys(["Enter"]).unwrap(); // enters banks/, lands on acid_house.grooves.json
        assert_eq!(
            app.overlays.file_hub().unwrap().entries[app.overlays.file_hub().unwrap().cursor].kind,
            FileEntryKind::FilterGrooveBank
        );
        app.press_keys(["Enter"]).unwrap(); // loads & auto-closes
        assert_eq!(app.mode_name(), "STUDIO");
        assert!(app.overlays.file_hub().is_none());
        assert_eq!(app.assets.filter_grooves.len(), 2);

        // 5. Ambiguously named `.json` groove bank via Finder (`OpenProject` & `ImportAsset`) loads & closes cleanly.
        app.open_file_hub(FileHubTab::Import);
        app.apply_file_dialog_result(
            FileDialogRequest::ImportAsset,
            PathBuf::from("/virtual/studio/custom_grooves.json"),
        )
        .unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert!(app.overlays.file_hub().is_none());
        assert_eq!(
            app.assets.filter_grooves.preset(5).name,
            "05 Weird Polyrhythm"
        );

        // 6. Corrupt explicit `*.grooves.json` while project is dirty returns Err, stays in FileHub (never ConfirmAction::Open),
        //    and preserves the active bank.
        app.apply(Action::SetTempo { bpm: 131.0 }).unwrap();
        assert!(app.dirty());
        app.open_file_hub(FileHubTab::Browse);
        let bad_idx = app
            .overlays
            .file_hub()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.label == "broken.grooves.json")
            .expect("broken.grooves.json listed");
        app.overlays.file_hub_mut().unwrap().cursor = bad_idx;
        let err = app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(err.is_err());
        assert_eq!(app.mode_name(), "FILES");
        assert!(app.overlays.file_hub().is_some());
        assert_eq!(
            app.assets.filter_grooves.preset(5).name,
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
            .overlays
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
            app.overlays.file_hub().unwrap().editing_field.as_deref(),
            Some(orig_path.as_str()),
            "Ctrl/Alt chords must never type characters into FileHub path editor"
        );
        app.press_keys(["Esc"]).unwrap();

        // 2. Unhandled Ctrl+1..5 does not switch FileHub tabs.
        assert_eq!(app.overlays.file_hub().unwrap().tab, FileHubTab::Save);
        app.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::CONTROL))
            .unwrap();
        assert_eq!(app.overlays.file_hub().unwrap().tab, FileHubTab::Save);

        // 3. Export edit sub-mode handles keys BEFORE global tab-switching keys (`1`, `2`).
        app.press_keys(["5"]).unwrap();
        assert_eq!(app.overlays.file_hub().unwrap().tab, FileHubTab::Export);
        app.press_keys(["e"]).unwrap();
        assert!(app.overlays.file_hub().unwrap().editing_export);
        for key in [KeyCode::Char('1'), KeyCode::Char('2')] {
            app.handle_key(KeyEvent::new(key, KeyModifiers::NONE))
                .unwrap();
            assert_eq!(
                app.overlays.file_hub().unwrap().tab,
                FileHubTab::Export,
                "Export edit mode must not switch tabs on {key:?}"
            );
            assert!(app.overlays.file_hub().unwrap().editing_export);
        }
        app.press_keys(["Esc"]).unwrap();
        assert!(!app.overlays.file_hub().unwrap().editing_export);
        assert_eq!(app.overlays.file_hub().unwrap().tab, FileHubTab::Export);
    }
}
