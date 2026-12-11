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
        self.assets.library.invalidate_decoded_cache();
        self.sync_loaded_samples();
        self.status = format!(
            "Reloaded samples · {} unavailable",
            self.assets.issues.len()
        );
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
        let mut out = Outcome::default();
        if let Some(dev) = device {
            out.merge(self.set_audio_input_choice(dev));
        }
        if let Some(m) = mode {
            out.merge(self.set_audio_input_mode_choice(m));
        }
        if let Some(ms) = latency_ms {
            ensure!(ms.is_finite(), "Recording latency trim must be finite");
            out.merge(self.set_audio_latency_trim_ms(ms));
        }
        if let Some(mon) = monitor {
            out.merge(self.set_audio_input_monitor_choice(mon));
        }
        Ok(out)
    }

    pub(crate) fn apply_save(&mut self, path: PathBuf) -> Result<Outcome> {
        let parent = absolute_parent_with_io(self.io.as_ref(), &path)?;
        let preview = self.cancel_active_preview_browser()?;
        let saved = self.build_saved_project(&parent);
        document::atomic_save_with_io(self.io.as_ref(), &saved, self.doc.flags(), &path)?;
        let base_changed = parent != *self.doc.asset_base();
        let bindings_changed = document::sample_bindings_changed(self.doc.project(), &saved);
        self.doc
            .record_saved_at(saved, parent.clone(), path.clone());
        let file_name = path
            .file_name()
            .unwrap_or_else(|| std::ffi::OsStr::new("project.json"));
        self.assets
            .library
            .set_project_path(&parent.join(file_name));
        if base_changed || bindings_changed {
            self.sync_loaded_samples();
        }
        if base_changed {
            if !self.assets.custom_presets {
                self.reload_presets();
            } else {
                self.reload_filter_grooves();
            }
        }
        self.record_recent_project(&path);
        self.maybe_persist_config();
        self.status = format!("Saved {}", path.display());
        let mut out = Outcome {
            samples_changed: base_changed || bindings_changed,
            ..Outcome::default()
        };
        out.merge(preview);
        if let Some(pending) = self.overlays.take_pending_confirm() {
            self.overlays.take_file_hub();
            let next = self.execute_confirmed_action(pending)?;
            out.merge(next);
        }
        Ok(out)
    }

    pub(crate) fn apply_load(&mut self, path: PathBuf) -> Result<Outcome> {
        if crate::find_import_format_for_path(self.io.as_ref(), &path).is_some()
            || self.io.is_known_import_path(&path)
        {
            return self.apply_import_external(path);
        }
        let (project, flags) = load_document_with_io(self.io.as_ref(), &path)?;
        let base = absolute_parent_with_io(self.io.as_ref(), &path)?;
        self.record_recent_project(&path);
        self.maybe_persist_config();
        self.replace_document(project, flags, base, path, false)
    }

    pub(crate) fn apply_import_external(&mut self, path: PathBuf) -> Result<Outcome> {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let Some(spec) = crate::find_import_format_for_path(self.io.as_ref(), &path) else {
            // Surface the host's format-specific disabled-feature or unsupported-format error.
            let _ = self
                .io
                .import_bytes_with_presets(ext, &[], "", &self.assets.presets)?;
            anyhow::bail!("Unsupported import format for {}", path.display());
        };
        let bytes = self
            .io
            .read_bounded(&path, spec.max_bytes)
            .with_context(|| format!("Failed to read external song {}", path.display()))?;
        let fallback = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(spec.label);
        let imported =
            self.io
                .import_bytes_with_presets(ext, &bytes, fallback, &self.assets.presets)?;
        let base = absolute_parent_with_io(self.io.as_ref(), &path)?;
        let json_path = path.with_extension("cadence.json");
        self.record_recent_project(&path);
        self.maybe_persist_config();
        let out = self.replace_document(
            imported.project,
            LiveFlags::default(),
            base,
            json_path,
            true,
        )?;
        self.status = imported.status_line;
        Ok(out)
    }

    pub(crate) fn apply_new(&mut self, title: Option<String>) -> Result<Outcome> {
        let mut project = Project::empty_with_config(&self.config);
        if let Some(title) = title {
            project.title = cadence_core::domain::SongName::new(title, "Project")?;
        }
        let untitled_path = self.doc.asset_base().join("untitled.json");
        self.replace_document(
            project,
            LiveFlags::default(),
            self.doc.asset_base().clone(),
            untitled_path,
            true,
        )
    }

    pub(crate) fn apply_export(&mut self, path: PathBuf, bars: Option<u32>) -> Result<Outcome> {
        self.ensure_samples_ready()?;
        let project = self.doc.project();
        let bars = bars.unwrap_or(project.bars.get() as u32);
        let steps = project.bar_map().bar_start(bars as usize);
        self.status = format!("Exporting {}...", path.display());
        Ok(Outcome {
            export: Some(ExportRequest {
                path,
                bars,
                start_step: 0,
                steps,
                sample_rate: self.effective_audio_sample_rate(0),
                mode: ExportMode::MasterWav,
                use_take: false,
            }),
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
