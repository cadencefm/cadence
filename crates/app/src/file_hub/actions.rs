//! File Hub Open/Save/Import/Export execution and native OS Finder dialog routing.
use super::{
    browse::{classify_json, is_take_jsonl_path},
    ExportMode, ExportScopeKind, FileDialogRequest, FileEntryKind, FileHubState, FileHubTab,
};
use crate::*;
use cadence_core::store::BundleReport;

impl App {
    /// Save a self-contained portable project bundle (`project.json` + copied `samples/`).
    pub fn save_portable_bundle_to(&mut self, target_dir: &Path) -> Result<BundleReport> {
        let bundle = self.durable_document().portable_bundle()?;
        let report = self.io.save_portable_bundle(&bundle, target_dir)?;
        let missing_note = if report.missing_samples.is_empty() {
            String::new()
        } else {
            format!(" ({} missing)", report.missing_samples.len())
        };
        self.feedback.show(format!(
            "Bundled → {} ({} sample{}{})",
            report.project_path.display(),
            report.samples_copied,
            if report.samples_copied == 1 { "" } else { "s" },
            missing_note
        ));
        self.note_project_success(&report.project_path);
        Ok(report)
    }

    /// Build a rich `ExportRequest` from custom parameters.
    pub fn build_export_request(
        &self,
        path: PathBuf,
        mode: ExportMode,
        scope: ExportScopeKind,
        custom_bars: u32,
        sample_rate: u32,
    ) -> Result<ExportRequest> {
        ensure!(
            scope.mode(mode) == mode,
            "Active Take exports a single stereo WAV"
        );
        let document = self.durable_document();
        let full_song = || (0, document.project().arrangement_steps() as u64);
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
                arrangement((0, document.project().bar_map().bar_start(bars.get())))
            }
        };
        if matches!(source, ExportSource::Arrangement { .. }) {
            document.ensure_samples_ready()?;
        }
        Ok(ExportRequest {
            path,
            source,
            sample_rate,
        })
    }

    /// Save the active MIDI profile (including user-learned bindings) to `path` and persist its path in `UserConfig`.
    pub(crate) fn save_active_midi_profile(&mut self, path: &Path) -> Result<()> {
        let mut prof = self.active_midi_profile();
        prof.mappings = self
            .effective_midi_mappings()
            .into_iter()
            .map(|(m, _)| m)
            .collect();
        self.io.save_midi_profile(path, &prof)?;
        self.activate_midi_profile(Some(prof));
        self.preferences.profile_path(path);
        self.maybe_persist_config();
        self.feedback
            .show(format!("Saved MIDI profile → {}", path.display()));
        Ok(())
    }

    /// Load a custom MIDI controller profile JSON file via `self.io` (shared by FileHub and Devices),
    /// persisting `config.midi_profile_path` cleanly for future sessions.
    pub(crate) fn load_midi_profile_from_path(&mut self, path: &Path) -> Result<Outcome> {
        let prof = self.io.load_midi_profile(path)?;
        self.feedback.show(format!(
            "Loaded MIDI profile '{}' ({} bindings)",
            prof.name,
            prof.mappings.len()
        ));
        self.activate_midi_profile(Some(prof));
        self.preferences.profile_path(path);
        self.maybe_persist_config();
        Ok(Outcome {
            midi_feedback: self.force_midi_feedback_sync(),
            ..Outcome::default()
        })
    }

    /// Load a custom MIDI controller profile through FileHub (Open tab, Import tab, or
    /// native Finder dialog), closing FileHub on success while preserving FileHub state on error.
    pub(super) fn load_file_hub_midi_profile(&mut self, path: &Path) -> Result<Outcome> {
        let out = self.load_midi_profile_from_path(path)?;
        self.overlays.take_file_hub();
        Ok(out)
    }

    /// Load a Filter Groove Bank JSON file through FileHub (Browse tab, Import tab, or
    /// native Finder dialog), closing FileHub on success while preserving FileHub state on error.
    pub(super) fn load_file_hub_groove_bank(&mut self, path: &Path) -> Result<Outcome> {
        let out = self.load_filter_groove_bank_from_path(path)?;
        self.overlays.take_file_hub();
        Ok(out)
    }

    fn apply_export_dialog_result(&mut self, mode: ExportMode, path: PathBuf) -> Result<Outcome> {
        if let Some(hub) = self.overlays.file_hub() {
            ensure!(
                hub.tab == FileHubTab::Export && hub.export_mode() == mode,
                "Export destination changed while choosing a path"
            );
        }
        let (scope, custom_bars, sample_rate) = self.overlays.file_hub().map_or(
            (
                ExportScopeKind::FullSong,
                self.doc.project().bars.get() as u32,
                48_000,
            ),
            |h| (h.export_scope, h.export_custom_bars, h.export_sample_rate),
        );
        let export = self.build_export_request(path, mode, scope, custom_bars, sample_rate)?;
        if let Some(hub) = self.overlays.file_hub_mut() {
            hub.set_export_dest(export.path.display().to_string());
        }
        Ok(Outcome {
            export: Some(export),
            ..Outcome::default()
        })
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
            FileDialogRequest::OpenProject | FileDialogRequest::ImportAsset => {
                self.import_file_hub_asset(&path)
            }
            FileDialogRequest::SaveProjectAs { .. } => {
                if let Some(hub) = self.overlays.file_hub_mut() {
                    hub.save_as_path = path.display().to_string();
                }
                self.save_chosen_project(path)
            }
            FileDialogRequest::SaveBundleDir => {
                if let Some(hub) = self.overlays.file_hub_mut() {
                    hub.bundle_dir = path.display().to_string();
                }
                self.save_portable_bundle_to(&path)?;
                Ok(Outcome::default())
            }
            FileDialogRequest::SaveRackPreset { .. } => {
                if let Some(hub) = self.overlays.file_hub_mut() {
                    hub.preset_path = path.display().to_string();
                }
                self.save_active_rack_preset(&path)?;
                Ok(Outcome::default())
            }
            FileDialogRequest::SaveMidiProfile { .. } => {
                if let Some(hub) = self.overlays.file_hub_mut() {
                    hub.midi_profile_path = path.display().to_string();
                }
                self.save_active_midi_profile(&path)?;
                Ok(Outcome::default())
            }
            FileDialogRequest::SaveTake { .. } => {
                if let Some(hub) = self.overlays.file_hub_mut() {
                    hub.take_path = path.display().to_string();
                }
                self.save_take_action(Some(path))
            }
            FileDialogRequest::ExportWav { .. } => {
                self.apply_export_dialog_result(ExportMode::MasterWav, path)
            }
            FileDialogRequest::ExportStemsDir => {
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
        self.overlays.take_file_hub();
        if self.detail() != Detail::Rack(RackRef::Rack(rack_id)) || !self.deck_focused() {
            self.open_rack(RackRef::Rack(rack_id))?;
        }
        let missing_count = self.assets.missing_in_rack(rack_id);
        self.feedback.show(if missing_count > 0 {
            format!(
                "Loaded preset {preset_name} into {rack_name} ({missing_count} missing sample{} — check Assets)",
                if missing_count == 1 { "" } else { "s" }
            )
        } else {
            format!("Loaded preset {preset_name} into {rack_name}")
        });
        Ok(out)
    }

    /// Reinspect the chosen file. The listing may be stale or may have deferred
    /// its preview. Only the selected decoder may change the session.
    pub(super) fn import_file_hub_asset(&mut self, path: &Path) -> Result<Outcome> {
        if is_take_jsonl_path(path) {
            return self.load_or_confirm_take(path.to_path_buf());
        }
        if self.io.is_external_song(path) {
            return self.request_open_project(path.to_owned());
        }
        let summary = self.io.peek_file_summary(path);
        if let Some(FileMetadataSummary::UnsupportedProject { reason }) = &summary {
            bail!("{reason}");
        }
        // A native document can exceed the metadata preview limit. Validate
        // it before asking whether to discard a dirty song.
        if matches!(summary, Some(FileMetadataSummary::TooLarge { .. })) {
            if self.dirty() {
                self.io.load_document(path)?;
            }
            return self.request_open_project(path.to_owned());
        }
        match classify_json(path, summary.as_ref()) {
            FileEntryKind::MidiProfile => self.load_file_hub_midi_profile(path),
            FileEntryKind::FilterGrooveBank => self.load_file_hub_groove_bank(path),
            FileEntryKind::RackPreset => {
                let preset = self.load_preset_from_io(path)?;
                self.load_file_hub_preset(preset)
            }
            FileEntryKind::Project => self.request_open_project(path.to_owned()),
            _ => bail!(
                "Unrecognized or malformed Cadence JSON file {}",
                path.display()
            ),
        }
    }

    pub(crate) fn request_file_hub_dialog(&mut self, hub: &FileHubState) -> Outcome {
        let req = match hub.tab {
            FileHubTab::Quick | FileHubTab::Browse => FileDialogRequest::OpenProject,
            FileHubTab::Save => match hub.cursor {
                2 => FileDialogRequest::SaveBundleDir,
                3 => FileDialogRequest::SaveRackPreset {
                    default_name: Path::new(&hub.preset_path)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("instrument.preset.json")
                        .to_string(),
                },
                4 => FileDialogRequest::SaveMidiProfile {
                    default_name: Path::new(&hub.midi_profile_path)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("midi-profile.midi.json")
                        .to_string(),
                },
                5 => FileDialogRequest::SaveTake {
                    default_name: Path::new(&hub.take_path)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("live.take.jsonl")
                        .to_string(),
                },
                _ => FileDialogRequest::SaveProjectAs {
                    default_name: hub
                        .project_destination(&self.doc)
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("project.json")
                        .to_owned(),
                },
            },
            FileHubTab::Import => FileDialogRequest::ImportAsset,
            FileHubTab::Export => match hub.export_mode() {
                ExportMode::MasterWav => FileDialogRequest::ExportWav {
                    default_name: Path::new(hub.export_dest())
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("mix.wav")
                        .to_string(),
                },
                ExportMode::MasterAndStems => FileDialogRequest::ExportStemsDir,
            },
        };
        self.feedback.show("Opening native OS file dialog…".into());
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
        let Some(binding) = crate::commands::resolve_file_hub_save_binding(key.code) else {
            return Ok(Outcome::default());
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return Ok(Outcome::default());
        }
        use crate::commands::FileHubSaveVerb;
        match binding.verb {
            FileHubSaveVerb::PrevTab => {
                hub.tab = hub.tab.cycle(-1);
                hub.cursor = 0;
                self.refresh_file_hub_entries(hub);
            }
            FileHubSaveVerb::NextTab => {
                hub.tab = hub.tab.cycle(1);
                hub.cursor = 0;
                self.refresh_file_hub_entries(hub);
            }
            FileHubSaveVerb::NextRow => {
                hub.cursor = (hub.cursor + 1).min(hub.row_count().saturating_sub(1));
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
                    return self.request_save_to(hub.project_destination(&self.doc).to_owned())
                }
                2 => {
                    let dir = PathBuf::from(&hub.bundle_dir);
                    self.save_portable_bundle_to(&dir)?;
                    return Ok(Outcome::default());
                }
                3 => {
                    let path = PathBuf::from(&hub.preset_path);
                    self.save_active_rack_preset(&path)?;
                }
                4 => {
                    let path = PathBuf::from(&hub.midi_profile_path);
                    self.save_active_midi_profile(&path)?;
                }
                5 => {
                    let path = PathBuf::from(&hub.take_path);
                    return self.write_take_to(path, cadence_core::store::WriteMode::CreateNew);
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
        const ROWS: usize = 5;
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
        let adjust_row = |hub: &mut FileHubState, dir: isize| match hub.cursor {
            0 => hub.toggle_export_mode(),
            1 => hub.export_scope = hub.export_scope.cycle(dir),
            2 => hub.cycle_export_sample_rate(dir),
            _ => {}
        };
        use crate::commands::FileHubExportVerb;
        match binding.verb {
            FileHubExportVerb::NextRow => {
                hub.cursor = (hub.cursor + 1).min(ROWS - 1);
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
                if hub.cursor == 3 {
                    hub.editing_field = Some(hub.export_dest().to_owned());
                } else {
                    hub.editing_export = true;
                    self.feedback.show("File Hub · Edit export options".into());
                }
            }
            FileHubExportVerb::AdjustOption(dir) => {
                adjust_row(hub, dir);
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
            FileHubExportVerb::ActivateOrRender => {
                if hub.cursor == 3 {
                    hub.editing_export = false;
                    hub.editing_field = Some(hub.export_dest().to_owned());
                } else if hub.cursor == 4 {
                    hub.editing_export = false;
                    let export = self.build_export_request(
                        PathBuf::from(hub.export_dest()),
                        hub.export_mode(),
                        hub.export_scope,
                        hub.export_custom_bars,
                        hub.export_sample_rate,
                    )?;
                    self.feedback
                        .show(format!("Rendering → {}…", export.path.display()));
                    return Ok(Outcome {
                        export: Some(export),
                        ..Outcome::default()
                    });
                } else {
                    adjust_row(hub, 1);
                }
            }
        }
        Ok(Outcome::default())
    }
}
