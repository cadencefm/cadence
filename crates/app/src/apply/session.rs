//! Project document lifecycle, sample reloading, export, and revision-checked execution.
use crate::*;

impl App {
    pub(crate) fn apply_inspect_assets(&self) -> Outcome {
        Outcome {
            inspection: Some(InspectionReport::Assets(self.inspect_assets())),
            ..Outcome::default()
        }
    }

    pub(crate) fn apply_reload_samples(&mut self) -> Outcome {
        self.assets.invalidate_samples();
        self.sync_loaded_samples();
        self.feedback.show(format!(
            "Reloaded samples · {} unavailable",
            self.assets.issues().len()
        ));
        Outcome {
            samples_changed: true,
            ..Outcome::default()
        }
    }

    pub(crate) fn apply_reload_presets(&mut self) -> Outcome {
        self.reload_presets_with_status();
        Outcome {
            changed: true,
            ..Outcome::default()
        }
    }

    pub(crate) fn apply_save_bundle(&mut self, dir: PathBuf) -> Result<Outcome> {
        self.save_portable_bundle_to(&dir)?;
        Ok(Outcome::default())
    }

    pub(crate) fn apply_set_midi_profile(&mut self, profile: String) -> Result<Outcome> {
        let normalized = profile.trim().to_ascii_lowercase();
        ensure!(
            matches!(
                normalized.as_str(),
                "generic"
                    | "standard_cc"
                    | "standard"
                    | "minilab3"
                    | "minilab3_daw"
                    | "minilab_3"
                    | "arturia_minilab3"
            ),
            "Unknown MIDI profile '{profile}'; use generic, standard_cc, or minilab3_daw"
        );
        Ok(self.apply_builtin_midi_profile(&normalized, false))
    }

    pub(crate) fn apply_configure_audio_input(
        &mut self,
        device: Option<Option<String>>,
        mode: Option<cadence_core::runtime::AudioInputMode>,
        latency_ms: Option<f32>,
        monitor: Option<cadence_core::runtime::InputMonitorMode>,
    ) -> Result<Outcome> {
        use crate::preferences::InputEdit;
        self.configure_audio_input(
            [
                device.map(InputEdit::Device),
                mode.map(InputEdit::Mode),
                latency_ms.map(InputEdit::Latency),
                monitor.map(InputEdit::Monitor),
            ]
            .into_iter()
            .flatten(),
        )
    }

    pub(crate) fn apply_save(&mut self, path: PathBuf) -> Result<Outcome> {
        let parent = absolute_parent_with_io(self.io.as_ref(), &path)?;
        let preview = self.cancel_active_preview_browser()?;
        let saved = self.build_saved_project(&parent);
        document::atomic_save_with_io(self.io.as_ref(), &saved, self.doc.flags(), &path)?;
        let base_changed = parent != *self.doc.asset_base();
        let bindings_changed = document::sample_bindings_changed(self.doc.project(), &saved);
        self.doc.record_saved_at(saved, parent, path.clone());
        if base_changed {
            self.refresh_catalogs(state::CatalogRefresh::Project);
        }
        if base_changed || bindings_changed {
            self.sync_loaded_samples();
        }
        self.feedback.show(format!("Saved {}", path.display()));
        self.note_project_success(&path);
        let mut out = Outcome {
            samples_changed: base_changed || bindings_changed,
            ..Outcome::default()
        };
        out.merge(preview);
        Ok(out)
    }

    pub(crate) fn apply_export(&mut self, path: PathBuf, bars: Option<u32>) -> Result<Outcome> {
        let scope = if bars.is_some() {
            ExportScopeKind::CustomBars
        } else {
            ExportScopeKind::FullSong
        };
        let export = self.build_export_request(
            path,
            ExportMode::MasterWav,
            scope,
            bars.unwrap_or_default(),
            self.effective_audio_sample_rate(0),
        )?;
        self.feedback
            .show(format!("Exporting {}...", export.path.display()));
        Ok(Outcome {
            export: Some(export),
            ..Outcome::default()
        })
    }

    /// Apply an [`Action`] after verifying an optional expected document revision.
    pub fn apply_checked(
        &mut self,
        expected_revision: Option<u64>,
        action: Action,
    ) -> Result<Outcome> {
        if let Some(revision) = expected_revision {
            ensure!(
                revision == self.doc.revision(),
                "Revision conflict: expected {revision}, current {}",
                self.doc.revision()
            );
        }
        self.apply(action)
    }
}
