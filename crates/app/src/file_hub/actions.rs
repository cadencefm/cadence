//! File Hub Open/Save/Import/Export execution and native OS Finder dialog routing.
use super::{
    browse::{classify_json, is_take_jsonl_path},
    ExportScopeKind, FileEntryKind, FileHubState, SaveRow,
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

    pub(crate) fn install_midi_profile(
        &mut self,
        profile: cadence_core::midi_map::MidiProfile,
        path: &Path,
        mut message: String,
    ) -> String {
        self.activate_midi_profile(Some(profile));
        self.preferences.profile_path(path);
        if let Err(error) = self.preferences.persist_if_enabled(self.io.as_ref()) {
            message.push_str(&format!(" · settings not saved: {error:#}"));
        }
        message
    }

    /// Activate a loaded profile and retain pending settings on a configuration write error.
    pub(crate) fn load_midi_profile_from_path(&mut self, path: &Path) -> Result<Outcome> {
        let profile = self.io.load_midi_profile(path)?;
        let message = format!(
            "Loaded MIDI profile '{}' ({} bindings)",
            profile.name,
            profile.mappings.len()
        );
        let status = self.install_midi_profile(profile, path, message);
        self.feedback.show(status);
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
                hub.editing_field = hub
                    .save_row()
                    .filter(|&row| row != SaveRow::Project)
                    .map(|row| hub.path_for(row, &self.doc).display().to_string());
            }
            FileHubSaveVerb::RunRow => {
                let row = hub.save_row().context("Select a save destination")?;
                let path = hub.path_for(row, &self.doc).to_owned();
                return match row {
                    SaveRow::Project | SaveRow::ProjectAs => self.request_save_to(path),
                    SaveRow::Bundle => {
                        self.save_portable_bundle_to(&path)?;
                        Ok(Outcome::default())
                    }
                    SaveRow::Preset => self.request_rack_preset_save(&path),
                    SaveRow::MidiProfile => self.request_midi_profile_save(&path),
                    SaveRow::Take => self.propose_take_save(path),
                };
            }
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
                        .show(format!("Rendering → {}…", export.path().display()));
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
