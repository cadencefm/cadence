//! File Hub Open/Save/Import/Export execution and native OS Finder dialog routing.
use super::{
    browse::{classify_json, is_take_jsonl_path},
    slugify, ExportMode, ExportRow, ExportScopeKind, FileDialogRequest, FileEntryKind,
    FileHubState, FileHubTab,
};
use crate::midi::ProfileChoice;
use crate::saving::{AfterSave, Approved, Consent, Save};
use crate::*;
use cadence_core::midi_map::MidiProfile;
use cadence_core::store::BundleReport;
use cadence_core::wav::WavFormat;
use std::collections::HashMap;

impl FileHubState {
    /// What follows a song saved from here. The question that waits for it stays in the sheet, so
    /// a save that is called off can still be tried again.
    fn when_saved(&self) -> AfterSave {
        AfterSave::CloseHub(self.after_save.clone().map(Box::new))
    }
}

impl ExportMode {
    /// The system's dialog asks before it hands over a WAV that is there. Choosing a folder says
    /// nothing about what is in it.
    fn dialog_consent(self) -> Consent {
        match self {
            Self::MasterWav => Consent::Given,
            Self::MasterAndStems => Consent::Ask,
        }
    }
}

impl App {
    /// Save a self-contained portable project bundle (`project.json` + copied `samples/`).
    pub(crate) fn write_portable_bundle(&mut self, folder: &Approved) -> Result<BundleReport> {
        let resolved: HashMap<_, _>;
        let paths = if let Some(original) = self.overlays().preview_document(self.doc()) {
            &original.samples
        } else {
            resolved = self.assets().sample_paths();
            &resolved
        };
        let report = self.assets().save_bundle(
            self.io().as_ref(),
            self.doc(),
            self.committed_project(),
            paths,
            folder,
        )?;
        let missing_note = if report.missing_samples.is_empty() {
            String::new()
        } else {
            format!(" ({} missing)", report.missing_samples.len())
        };
        self.set_status(format!(
            "Bundled → {} ({} sample{}{})",
            report.project_path.display(),
            report.samples_copied,
            if report.samples_copied == 1 { "" } else { "s" },
            missing_note
        ));
        self.note_project_success(&report.project_path);
        Ok(report)
    }

    fn active_rack_preset(&self, path: PathBuf) -> Result<Save> {
        let rack = self
            .active_voice_rack_id()
            .context("Select a Voice Rack to save as a preset")?;
        self.rack_preset(rack, None, None, path, AfterSave::Stay)
    }

    /// The song or take to export, checked before anything is asked or written.
    pub(crate) fn plan_export(
        &self,
        path: PathBuf,
        mode: ExportMode,
        scope: ExportScopeKind,
        custom_bars: u32,
        format: WavFormat,
        sample_rate: u32,
    ) -> Result<Save> {
        ensure!(
            scope.mode(mode) == mode,
            "Active Take exports a single stereo WAV"
        );
        let full_song = || (0, self.doc().project().arrangement_steps() as u64);
        let arrangement = |(start_step, steps)| ExportSource::Arrangement {
            mode,
            start_step,
            steps,
        };
        let source = match scope {
            ExportScopeKind::ActiveTake => {
                ensure!(
                    self.takes().has_material(),
                    "No recorded take yet · play a performance first"
                );
                ExportSource::ActiveTake
            }
            ExportScopeKind::FullSong => arrangement(full_song()),
            ExportScopeKind::LoopRegion => {
                arrangement(self.playing_loop().map_or_else(full_song, |(start, end)| {
                    (
                        u64::from(start),
                        u64::from(end.saturating_sub(start)).max(1),
                    )
                }))
            }
            ExportScopeKind::CustomBars => {
                let bars = cadence_core::domain::BarCount::new(custom_bars as usize)?;
                arrangement((0, self.doc().project().bar_map().bar_start(bars.get())))
            }
        };
        if matches!(source, ExportSource::Arrangement { .. }) {
            self.ensure_samples_ready()?;
        }
        Ok(Save::Export {
            path,
            source,
            format,
            sample_rate,
        })
    }

    /// [`plan_export`](Self::plan_export) in the format and at the rate chosen for every song.
    fn plan_remembered_export(
        &self,
        path: PathBuf,
        mode: ExportMode,
        scope: ExportScopeKind,
        custom_bars: u32,
    ) -> Result<Save> {
        let config = self.config();
        let (format, rate) = (config.export_format(), config.export_sample_rate);
        self.plan_export(path, mode, scope, custom_bars, format, rate)
    }

    fn adjust_export_row(
        &mut self,
        hub: &mut FileHubState,
        row: ExportRow,
        dir: isize,
    ) -> Result<()> {
        match row {
            ExportRow::Mode => hub.toggle_export_mode(),
            ExportRow::Scope => hub.export_scope = hub.export_scope.cycle(dir),
            ExportRow::Rate => {
                let rates = self.export_sample_rates();
                let chosen = self.config().export_sample_rate;
                let at = rates.iter().position(|&rate| rate == chosen).unwrap_or(0) as isize;
                let next = rates[(at + dir).rem_euclid(rates.len() as isize) as usize];
                self.preferences_mut().export_sample_rate(next)?;
                self.maybe_persist_config();
            }
            ExportRow::Depth => {
                let next = self.config().export_depth.cycle(dir as i32);
                self.preferences_mut().export_depth(next);
                self.maybe_persist_config();
            }
            ExportRow::Dither => {
                let next = !self.config().export_dither;
                self.preferences_mut().export_dither(next);
                self.maybe_persist_config();
            }
            ExportRow::Destination | ExportRow::Render => {}
        }
        Ok(())
    }

    /// A slip in a profile edited by hand stays there to be mended, whoever asks to replace it.
    pub(crate) fn check_midi_profile_readable(&self, path: &Path) -> Result<()> {
        if self.io().exists(path) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let read = self.io().load_midi_profile(path);
            read.with_context(|| format!("Left {name} as it was, because Cadence cannot read it"))?;
        }
        Ok(())
    }

    /// Save the active MIDI profile, learned controls included, and go on using it from its file.
    pub(crate) fn write_midi_profile(&mut self, to: &Approved) -> Result<()> {
        let path = to.path();
        self.check_midi_profile_readable(path)?;
        let mut prof = self.active_midi_profile();
        let id = MidiProfile::id_for_file(path);
        if prof.id != id {
            // A file of its own makes this a profile of its own, listed beside the original.
            prof.name.clone_from(&id);
            prof.id = id;
        }
        let mappings = self.effective_midi_mappings();
        prof.set_mappings(mappings.into_iter().map(|(mapping, _)| mapping));
        self.io().save_midi_profile(to, &prof)?;
        self.use_saved_midi_profile(path, prof);
        self.set_status(format!("Saved MIDI profile → {}", path.display()));
        Ok(())
    }

    /// Load a Filter Groove Bank JSON file through FileHub (Browse tab, Import tab, or
    /// native Finder dialog), closing FileHub on success while preserving FileHub state on error.
    pub(super) fn load_file_hub_groove_bank(&mut self, path: &Path) -> Result<Outcome> {
        let out = self.load_filter_groove_bank_from_path(path)?;
        self.overlays_mut().take_file_hub();
        Ok(out)
    }

    /// Route an arbitrary `.json` file opened from the Open tab or Finder dialog:
    /// detects `RackPreset` and `MidiProfile` JSON cleanly instead of sending them
    /// to the Cadence project loader, and surfaces parse errors directly for explicit
    /// `.preset.json` / `.midi.json` files without prompting for project replacement.
    pub(super) fn open_file_hub_json(&mut self, path: PathBuf) -> Result<Outcome> {
        self.import_file_hub_asset(&path, true)
    }

    fn apply_export_dialog_result(&mut self, mode: ExportMode, path: PathBuf) -> Result<Outcome> {
        if let Some(hub) = self.overlays().file_hub() {
            ensure!(
                hub.tab == FileHubTab::Export && hub.export_mode() == mode,
                "Export destination changed while choosing a path"
            );
        }
        let (scope, custom_bars) = self.overlays().file_hub().map_or(
            (
                ExportScopeKind::FullSong,
                self.doc().project().bars.get() as u32,
            ),
            |h| (h.export_scope, h.export_custom_bars),
        );
        let shown = path.display().to_string();
        let export = self.plan_remembered_export(path, mode, scope, custom_bars)?;
        if let Some(hub) = self.overlays_mut().file_hub_mut() {
            hub.set_export_dest(shown);
        }
        self.save(export, mode.dialog_consent())
    }

    fn finish_project_dialog(&mut self, request: &ProjectSaveRequest) -> Option<&mut FileHubState> {
        let hub = self
            .overlays_mut()
            .file_hub_mut()
            .filter(|hub| hub.save_dialog.as_ref() == Some(request))?;
        hub.save_dialog = None;
        Some(hub)
    }

    /// A dismissed native prompt cannot authorize a later save.
    pub fn cancel_file_dialog(&mut self, req: &FileDialogRequest) {
        if let FileDialogRequest::SaveProjectAs { request, .. } = req {
            if self.finish_project_dialog(request).is_none() {
                return;
            }
        }
        self.set_status("File dialog cancelled");
    }

    /// Handle a path selected by the user in a native OS Finder / file dialog (`rfd`).
    pub fn apply_file_dialog_result(
        &mut self,
        req: FileDialogRequest,
        path: PathBuf,
    ) -> Result<Outcome> {
        let res = self.apply_file_dialog_result_inner(req, path);
        self.sync_viewports();
        res
    }

    fn apply_file_dialog_result_inner(
        &mut self,
        req: FileDialogRequest,
        path: PathBuf,
    ) -> Result<Outcome> {
        match req {
            FileDialogRequest::OpenProject => self.open_file_hub_json(path),
            FileDialogRequest::SaveProjectAs { request, .. } => {
                let hub = self
                    .finish_project_dialog(&request)
                    .context("Save As prompt is no longer active")?;
                hub.save_as_path = path.display().to_string();
                let then = hub.when_saved();
                self.save(Save::Project { path, then }, Consent::Given)
            }
            FileDialogRequest::SaveBundleDir { .. } => {
                if let Some(hub) = self.overlays_mut().file_hub_mut() {
                    hub.bundle_dir = path.display().to_string();
                }
                // Choosing a folder says nothing about what is in it.
                self.save(Save::Bundle(path), Consent::Ask)
            }
            FileDialogRequest::SaveRackPreset { .. } => {
                if let Some(hub) = self.overlays_mut().file_hub_mut() {
                    hub.preset_path = path.display().to_string();
                }
                self.save(self.active_rack_preset(path)?, Consent::Given)
            }
            FileDialogRequest::SaveMidiProfile { .. } => {
                if let Some(hub) = self.overlays_mut().file_hub_mut() {
                    hub.midi_profile_path = path.display().to_string();
                }
                self.save(Save::MidiProfile(path), Consent::Given)
            }
            FileDialogRequest::SaveTake { .. } => {
                if let Some(hub) = self.overlays_mut().file_hub_mut() {
                    hub.take_path = path.display().to_string();
                }
                self.save_take_as(path, Consent::Given)
            }
            FileDialogRequest::ImportAsset => self.import_file_hub_asset(&path, false),
            FileDialogRequest::ExportWav { .. } => {
                self.apply_export_dialog_result(ExportMode::MasterWav, path)
            }
            FileDialogRequest::ExportStemsDir { .. } => {
                self.apply_export_dialog_result(ExportMode::MasterAndStems, path)
            }
            FileDialogRequest::PickSampleDir => {
                self.add_config_dir(SettingsDirKind::SampleDirs, path.display().to_string())?;
                Ok(Outcome {
                    samples_changed: true,
                    ..Outcome::default()
                })
            }
            FileDialogRequest::PickPresetDir => {
                self.add_config_dir(SettingsDirKind::PresetDirs, path.display().to_string())?;
                Ok(Outcome::default())
            }
            FileDialogRequest::PickWorkflowSampleFolder => self.apply_workflow_sample_folder(path),
        }
    }

    /// Load a validated [`RackPreset`] through FileHub (Open tab, Import tab, or
    /// native Finder dialog), closing FileHub and leaving focus cleanly on the Voice Rack.
    pub(super) fn load_file_hub_preset(&mut self, preset: RackPreset) -> Result<Outcome> {
        let rack_id = self
            .active_voice_rack_id()
            .context("Select a Voice Rack to load a Rack Preset")?;
        let preset_name = preset.name.clone();
        let rack_name = self.rack(rack_id).context("Rack missing")?.name.clone();
        let out = self.apply_loaded_rack_preset(rack_id, preset)?;
        self.overlays_mut().take_file_hub();
        if self.detail() != Detail::Rack(RackRef::Rack(rack_id)) || !self.deck_focused() {
            self.open_rack(RackRef::Rack(rack_id))?;
        }
        let missing_count = self.assets().missing_in_rack(rack_id);
        self.set_status(if missing_count > 0 {
            format!(
                "Loaded preset {preset_name} into {rack_name} ({missing_count} missing sample{} — check Assets)",
                if missing_count == 1 { "" } else { "s" }
            )
        } else {
            format!("Loaded preset {preset_name} into {rack_name}")
        });
        Ok(out)
    }

    pub(super) fn import_file_hub_asset(
        &mut self,
        path: &Path,
        allow_project_fallback: bool,
    ) -> Result<Outcome> {
        if is_take_jsonl_path(path) {
            return self.load_or_confirm_take(path.to_path_buf());
        }
        if self.is_external_song(path) {
            return self.request_project(ProjectRequest::ImportExternal(path.to_path_buf()));
        }
        // Explicit `.midi.json`, groove bank JSONs (`filter_grooves.json` / `*.grooves.json`),
        // and `.preset.json` (or files inside `presets/`) must never swallow parse errors and
        // fall through to a project replacement prompt.
        match classify_json(path) {
            FileEntryKind::MidiProfile => {
                return self.request_midi_profile(ProfileChoice::File(path.to_owned()));
            }
            FileEntryKind::FilterGrooveBank => {
                return self.load_file_hub_groove_bank(path);
            }
            FileEntryKind::RackPreset => {
                let preset = self.load_preset_from_io(path)?;
                return self.load_file_hub_preset(preset);
            }
            _ => {}
        }
        // Ambiguously named `.json`: try MIDI Profile, then Filter Groove Bank, then RackPreset.
        if let Ok(out) = self.request_midi_profile(ProfileChoice::File(path.to_owned())) {
            return Ok(out);
        }
        if let Ok(out) = self.load_file_hub_groove_bank(path) {
            return Ok(out);
        }
        match self.load_preset_from_io(path) {
            Ok(preset) => self.load_file_hub_preset(preset),
            Err(preset_err) if !allow_project_fallback => Err(preset_err),
            Err(_) => self.request_project(ProjectRequest::Open(path.to_path_buf())),
        }
    }

    pub(crate) fn request_file_hub_dialog(&mut self, hub: &mut FileHubState) -> Outcome {
        hub.save_dialog = None;
        let slug = slugify(&self.doc().project().title);
        let suggested = |row: &str, name: &str| {
            let path = Path::new(row);
            match path.file_name() {
                Some(_) => path.to_owned(),
                None => path.join(name),
            }
        };
        let req = match hub.tab {
            FileHubTab::Quick | FileHubTab::Browse => FileDialogRequest::OpenProject,
            FileHubTab::Save => match hub.cursor {
                2 => FileDialogRequest::SaveBundleDir {
                    suggested: hub.bundle_dir.clone().into(),
                },
                3 => FileDialogRequest::SaveRackPreset {
                    suggested: suggested(&hub.preset_path, "instrument.preset.json"),
                },
                4 => FileDialogRequest::SaveMidiProfile {
                    suggested: suggested(&hub.midi_profile_path, "midi-profile.midi.json"),
                },
                5 => FileDialogRequest::SaveTake {
                    suggested: suggested(&hub.take_path, "live.take.jsonl"),
                },
                _ => {
                    let request = super::ProjectSaveRequest(Default::default());
                    hub.save_dialog = Some(request.clone());
                    FileDialogRequest::SaveProjectAs {
                        suggested: suggested(&hub.save_as_path, &format!("{slug}.json")),
                        request,
                    }
                }
            },
            FileHubTab::Import => FileDialogRequest::ImportAsset,
            FileHubTab::Export => match hub.export_mode() {
                ExportMode::MasterWav => FileDialogRequest::ExportWav {
                    suggested: suggested(hub.export_dest(), "mix.wav"),
                },
                ExportMode::MasterAndStems => FileDialogRequest::ExportStemsDir {
                    suggested: hub.export_dest().into(),
                },
            },
        };
        self.set_status("Opening native OS file dialog…");
        Outcome {
            file_dialog: Some(req),
            ..Outcome::default()
        }
    }

    pub(super) fn handle_file_hub_save_key(
        &mut self,
        hub: &mut FileHubState,
        key: KeyEvent,
    ) -> Result<Outcome> {
        const ROWS: usize = 6;
        let Some(binding) = crate::commands::resolve_file_hub_save_binding(key.code) else {
            return Ok(Outcome::default());
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return Ok(Outcome::default());
        }
        use crate::commands::FileHubSaveVerb;
        match binding.verb {
            FileHubSaveVerb::PrevTab => self.switch_file_hub_tab(hub, hub.tab.cycle(-1)),
            FileHubSaveVerb::NextTab => self.switch_file_hub_tab(hub, hub.tab.cycle(1)),
            FileHubSaveVerb::NextRow => {
                hub.cursor = (hub.cursor + 1).min(ROWS - 1);
            }
            FileHubSaveVerb::PrevRow => {
                hub.cursor = hub.cursor.saturating_sub(1);
            }
            FileHubSaveVerb::EditPath => {
                hub.editing_field = match hub.cursor {
                    1 => Some(hub.save_as_path.clone()),
                    2 => Some(hub.bundle_dir.clone()),
                    3 => Some(hub.preset_path.clone()),
                    4 => Some(hub.midi_profile_path.clone()),
                    5 => Some(hub.take_path.clone()),
                    _ => None,
                };
            }
            FileHubSaveVerb::RunRow => match hub.cursor {
                0 | 1 => {
                    let path = if hub.cursor == 0 && !self.doc().is_untitled() {
                        self.doc().save_path().clone()
                    } else {
                        PathBuf::from(&hub.save_as_path)
                    };
                    let then = hub.when_saved();
                    return self.save(Save::Project { path, then }, Consent::Ask);
                }
                2 => {
                    let dir = PathBuf::from(&hub.bundle_dir);
                    return self.save(Save::Bundle(dir), Consent::Ask);
                }
                3 => {
                    let path = PathBuf::from(&hub.preset_path);
                    return self.save(self.active_rack_preset(path)?, Consent::Ask);
                }
                4 => {
                    let path = PathBuf::from(&hub.midi_profile_path);
                    return self.save(Save::MidiProfile(path), Consent::Ask);
                }
                5 => {
                    let path = PathBuf::from(&hub.take_path);
                    return self.save_take_as(path, Consent::Ask);
                }
                _ => {}
            },
        }
        Ok(Outcome::default())
    }

    pub(super) fn handle_file_hub_export_key(
        &mut self,
        hub: &mut FileHubState,
        key: KeyEvent,
    ) -> Result<Outcome> {
        let sub_mode = if hub.editing_export {
            crate::commands::OverlaySubMode::Edit
        } else {
            crate::commands::OverlaySubMode::Browse
        };
        let Some(binding) = crate::commands::resolve_file_hub_export_binding(sub_mode, key.code)
        else {
            return Ok(Outcome::default());
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return Ok(Outcome::default());
        }
        let rows = ExportRow::listed(self.config().export_depth);
        hub.cursor = hub.cursor.min(rows.len() - 1);
        let row = rows[hub.cursor];
        use crate::commands::FileHubExportVerb;
        match binding.verb {
            FileHubExportVerb::NextRow => {
                hub.cursor = (hub.cursor + 1).min(rows.len() - 1);
            }
            FileHubExportVerb::PrevRow => {
                hub.cursor = hub.cursor.saturating_sub(1);
            }
            FileHubExportVerb::PrevTab => {
                hub.tab = hub.tab.cycle(-1);
                hub.cursor = 0;
                self.refresh_file_hub_entries(hub);
            }
            FileHubExportVerb::NextTab => {
                hub.tab = hub.tab.cycle(1);
                hub.cursor = 0;
                self.refresh_file_hub_entries(hub);
            }
            FileHubExportVerb::EnterEditOrPath => {
                if row == ExportRow::Destination {
                    hub.editing_field = Some(hub.export_dest().to_owned());
                } else {
                    hub.editing_export = true;
                    self.set_status("File Hub · Edit export options");
                }
            }
            FileHubExportVerb::AdjustOption(dir) => {
                self.adjust_export_row(hub, row, dir)?;
            }
            FileHubExportVerb::AdjustCustomBars(delta) => {
                hub.export_scope = ExportScopeKind::CustomBars;
                if delta > 0 {
                    hub.export_custom_bars = (hub.export_custom_bars + delta as u32)
                        .min(cadence_core::material::MAX_BARS as u32);
                } else {
                    hub.export_custom_bars = hub
                        .export_custom_bars
                        .saturating_sub(delta.unsigned_abs())
                        .max(1);
                }
            }
            FileHubExportVerb::ActivateOrRender => match row {
                ExportRow::Destination => {
                    hub.editing_export = false;
                    hub.editing_field = Some(hub.export_dest().to_owned());
                }
                ExportRow::Render => {
                    hub.editing_export = false;
                    let export = self.plan_remembered_export(
                        PathBuf::from(hub.export_dest()),
                        hub.export_mode(),
                        hub.export_scope,
                        hub.export_custom_bars,
                    )?;
                    return self.save(export, Consent::Ask);
                }
                ExportRow::Mode
                | ExportRow::Scope
                | ExportRow::Rate
                | ExportRow::Depth
                | ExportRow::Dither => self.adjust_export_row(hub, row, 1)?,
            },
        }
        Ok(Outcome::default())
    }
}
