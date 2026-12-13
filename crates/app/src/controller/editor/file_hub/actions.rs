//! File Hub gestures resolve to operations before any session transition.
use super::*;
use crate::controller::dispatch::AssetSave;

impl Listing<'_> {
    /// Classify the selected file again after a bounded or stale directory preview.
    pub(in crate::controller) fn identify(&self, path: &Path) -> Result<FileEntryKind> {
        if browse::is_take_jsonl_path(path) {
            return Ok(FileEntryKind::Take);
        }
        if self.io.is_known_import_path(path)
            || find_import_format_for_path(self.io, path).is_some()
        {
            return Ok(FileEntryKind::Project);
        }
        let summary = self.io.peek_file_summary(path);
        match summary.as_ref() {
            Some(FileMetadataSummary::UnsupportedProject { reason }) => {
                bail!("{}: {reason}", path.display())
            }
            Some(FileMetadataSummary::TooLarge { .. }) => Ok(FileEntryKind::Json),
            _ => Ok(browse::classify_json(path, summary.as_ref())),
        }
    }
}

impl FileHubState {
    pub(super) fn activate(&mut self, doc: &Document) -> Result<Outcome> {
        Ok(match self.tab {
            FileHubTab::Save => {
                let row = self.save_row().context("Select a save destination")?;
                let path = self.path_for(row, doc).to_owned();
                match row {
                    SaveRow::Project | SaveRow::ProjectAs => {
                        Outcome::File(Operation::SaveProject(path))
                    }
                    SaveRow::Bundle => Outcome::SaveBundle(path),
                    SaveRow::Preset => Outcome::File(Operation::SaveAsset(AssetSave::Preset(path))),
                    SaveRow::MidiProfile => {
                        Outcome::File(Operation::SaveAsset(AssetSave::Profile(path)))
                    }
                    SaveRow::Take => Outcome::File(Operation::SaveTake(
                        crate::perform::TakeDestination::Proposed(path),
                    )),
                }
            }
            FileHubTab::Export => self.export_verb(commands::FileHubExportVerb::ActivateOrRender),
            FileHubTab::Import | FileHubTab::Quick | FileHubTab::Browse => self.open_entry(),
        })
    }

    pub(super) fn save_key(&mut self, doc: &Document, key: KeyEvent) -> Result<Outcome> {
        let hub = self;
        let Some(binding) = crate::commands::resolve_file_hub_save_binding(key.code) else {
            return Ok(Outcome::Done);
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return Ok(Outcome::Done);
        }
        use crate::commands::FileHubSaveVerb;
        match binding.verb {
            FileHubSaveVerb::PrevTab => {
                return Ok(Outcome::Navigate(Navigation::Tab(hub.tab.cycle(-1))))
            }
            FileHubSaveVerb::NextTab => {
                return Ok(Outcome::Navigate(Navigation::Tab(hub.tab.cycle(1))))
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
                    .map(|row| hub.path_for(row, doc).display().to_string());
            }
            FileHubSaveVerb::RunRow => return hub.activate(doc),
        }
        Ok(Outcome::Done)
    }

    pub(super) fn export_key(&mut self, key: KeyEvent) -> Result<Outcome> {
        let hub = self;
        let sub_mode = if hub.editing_export {
            crate::commands::OverlaySubMode::Edit
        } else {
            crate::commands::OverlaySubMode::Browse
        };
        let Some(binding) = crate::commands::resolve_file_hub_export_binding(sub_mode, key.code)
        else {
            return Ok(Outcome::Done);
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return Ok(Outcome::Done);
        }
        Ok(hub.export_verb(binding.verb))
    }
    fn export_verb(&mut self, verb: commands::FileHubExportVerb) -> Outcome {
        let hub = self;
        let adjust_row = |hub: &mut FileHubState, dir: isize| match hub.export_row() {
            Some(ExportRow::Mode) => hub.toggle_export_mode(),
            Some(ExportRow::Scope) => hub.export_scope = hub.export_scope.cycle(dir),
            Some(ExportRow::SampleRate) => hub.cycle_export_sample_rate(dir),
            Some(ExportRow::OutputPath | ExportRow::RenderNow) | None => {}
        };
        use crate::commands::FileHubExportVerb;
        match verb {
            FileHubExportVerb::NextRow => {
                hub.cursor = (hub.cursor + 1).min(hub.row_count().saturating_sub(1));
            }
            FileHubExportVerb::PrevRow => {
                hub.cursor = hub.cursor.saturating_sub(1);
            }
            FileHubExportVerb::PrevTab => {
                return Outcome::Navigate(Navigation::Tab(hub.tab.cycle(-1)))
            }
            FileHubExportVerb::NextTab => {
                return Outcome::Navigate(Navigation::Tab(hub.tab.cycle(1)))
            }
            FileHubExportVerb::EnterEditOrPath => match hub.export_row() {
                Some(ExportRow::OutputPath) => {
                    hub.editing_field = Some(hub.export_dest().to_owned());
                }
                Some(ExportRow::Mode | ExportRow::Scope | ExportRow::SampleRate) => {
                    hub.editing_export = true;
                    return Outcome::Message("File Hub · Edit export options".into());
                }
                Some(ExportRow::RenderNow) | None => {}
            },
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
            FileHubExportVerb::ActivateOrRender => match hub.export_row() {
                Some(ExportRow::OutputPath) => {
                    hub.editing_export = false;
                    hub.editing_field = Some(hub.export_dest().to_owned());
                }
                Some(ExportRow::RenderNow) => {
                    hub.editing_export = false;
                    let target = export::Destination::Suggested(PathBuf::from(hub.export_dest()));
                    return Outcome::File(Operation::Export(export::Export::from_hub(
                        hub,
                        hub.export_mode(),
                        target,
                    )));
                }
                Some(ExportRow::Mode | ExportRow::Scope | ExportRow::SampleRate) => {
                    adjust_row(hub, 1);
                }
                None => {}
            },
        }
        Outcome::Done
    }
}
