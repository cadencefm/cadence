//! Project document lifecycle, sample reloading, export, and structured JSON request responses.
use crate::*;

impl App {
    pub(super) fn apply_inspect_assets(&self) -> Outcome {
        Outcome {
            inspection: Some(self.inspect_assets()),
            ..Outcome::default()
        }
    }

    pub(super) fn apply_reload_samples(&mut self) -> Outcome {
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

    pub(super) fn apply_reload_presets(&mut self) -> Outcome {
        self.reload_presets_with_status();
        Outcome {
            changed: true,
            ..Outcome::default()
        }
    }

    pub(super) fn apply_save_bundle(&mut self, dir: PathBuf) -> Result<Outcome> {
        self.save_portable_bundle_to(&dir)?;
        Ok(Outcome::default())
    }

    pub(super) fn apply_set_midi_profile(&mut self, profile: String) -> Result<Outcome> {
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

    pub(super) fn apply_configure_audio_input(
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

    pub(super) fn apply_save(&mut self, path: PathBuf) -> Result<Outcome> {
        let parent = absolute_parent_with_io(self.io.as_ref(), &path)?;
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
        if let Some(pending) = self.pending_confirm_action.take() {
            self.overlays.take_file_hub();
            let next = self.execute_confirmed_action(pending)?;
            out.merge(next);
        }
        Ok(out)
    }

    pub(super) fn apply_load(&mut self, path: PathBuf) -> Result<Outcome> {
        if cadence_formats::find_import_format_for_path(&path).is_some()
            || cadence_formats::is_known_import_path(&path)
        {
            return self.apply_import_external(path);
        }
        let (project, flags) = load_document_with_io(self.io.as_ref(), &path)?;
        let base = absolute_parent_with_io(self.io.as_ref(), &path)?;
        self.record_recent_project(&path);
        self.maybe_persist_config();
        self.replace_document(project, flags, base, path, false)
    }

    pub(super) fn apply_import_external(&mut self, path: PathBuf) -> Result<Outcome> {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let Some(spec) = cadence_formats::find_import_format_for_path(&path) else {
            // Surface `cadence_formats`'s format-specific disabled-feature or unsupported-format error.
            let _ = cadence_formats::import_bytes_with_presets(ext, &[], "", &self.assets.presets)?;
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
        let imported = cadence_formats::import_bytes_with_presets(
            ext,
            &bytes,
            fallback,
            &self.assets.presets,
        )?;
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

    pub(super) fn apply_new(&mut self, title: Option<String>) -> Result<Outcome> {
        let mut project = Project::empty_with_config(&self.config);
        if let Some(title) = title {
            project.title = title;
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

    pub(super) fn apply_export(&mut self, path: PathBuf, bars: Option<u32>) -> Result<Outcome> {
        self.ensure_samples_ready()?;
        let project = self.doc.project();
        let bars = bars.unwrap_or(project.bars as u32);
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

    /// Full structured state JSON for standard `--script`, `--stdio`, and `--ctl` responses.
    pub fn full_state_response_json(
        &self,
        id: Option<serde_json::Value>,
        inspection: Option<serde_json::Value>,
    ) -> serde_json::Value {
        serde_json::json!({
            "id": id,
            "ok": true,
            "revision": self.doc.revision(),
            "mode": self.mode_name(),
            "message": self.status,
            "status": self.status,
            "dirty": self.dirty(),
            "bpm": self.doc.project().bpm,
            "time_signature": self.doc.project().time_signature.label(),
            "project": self.doc.project(),
            "flags": self.doc.flags(),
            "selection": {
                "workspace": self.workspace(),
                "arrange_view": self.arrange_ui.view,
                "arrange_step": self.arrange_ui.step,
                "event": self.selected_arrangement_event().map(|n| n.key),
                "node": self.selected_node,
                "lane": self.selected_lane,
                "placement": self.selected_placement,
                "instrument": self.selected_instrument,
                "channel": self.selected_channel,
                "scope": self.scope,
                "deck": {
                    "target": self.detail,
                    "visible": self.deck_visible(),
                    "pinned": self.deck_pinned(),
                    "zoomed": self.deck_zoomed(),
                }
            },
            "inspection": inspection,
            "ready": self.ready(),
            "sample_issues": self.assets.issues,
            "required_sample_issues": self.required_sample_issues(),
            "audition": self.audition_node(),
            "follow": self.follow_mode(),
            "live": self.live_state_json(),
        })
    }

    /// Lightweight response JSON omitting the full `Project` / `LiveFlags` dump for fast polling.
    pub fn compact_state_response_json(
        &self,
        id: Option<serde_json::Value>,
        inspection: Option<serde_json::Value>,
    ) -> serde_json::Value {
        let mut reply = serde_json::json!({
            "id": id,
            "ok": true,
            "revision": self.doc.revision(),
            "mode": self.mode_name(),
            "playing": self.live.playing,
            "step": self.transport.step,
            "bpm": self.doc.project().bpm,
            "time_signature": self.doc.project().time_signature.label(),
            "status": self.status,
            "message": self.status,
            "dirty": self.dirty(),
            "ready": self.ready(),
            "channel_meters": serde_json::json!([]),
            "effect_meters": serde_json::json!([]),
        });
        if let Some(insp) = inspection {
            reply["inspection"] = insp;
        }
        reply
    }

    pub fn execute_request(&mut self, request: Request) -> (serde_json::Value, Outcome) {
        let result = (|| {
            if let Some(revision) = request.expected_revision {
                ensure!(
                    revision == self.doc.revision(),
                    "Revision conflict: expected {revision}, current {}",
                    self.doc.revision()
                );
            }
            self.apply(request.action)
        })();
        match result {
            Ok(out) => {
                let reply = if request.compact {
                    self.compact_state_response_json(request.id, out.inspection.clone())
                } else {
                    self.full_state_response_json(request.id, out.inspection.clone())
                };
                (reply, out)
            }
            Err(error) => (
                serde_json::json!({"id":request.id,"ok":false,"revision":self.doc.revision(),"error":format!("{error:#}")}),
                Outcome::default(),
            ),
        }
    }
}
