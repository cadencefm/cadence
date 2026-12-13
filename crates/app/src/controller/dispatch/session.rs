//! Project document lifecycle, sample reloading, export, and revision-checked execution.
use super::playback::assets;
use crate::*;

use cadence_core::config::UserConfig;
use cadence_core::presets::PresetCatalog;

struct IncomingSong {
    project: Project,
    flags: LiveFlags,
    destination: DocumentPath,
    catalogs: assets::ProjectCatalogs,
    status: Option<String>,
    original: Option<PathBuf>,
}

impl SessionSource {
    fn prepare(
        self,
        io: &dyn HostIo,
        config: &UserConfig,
        search: assets::PresetSearch<'_>,
    ) -> Result<IncomingSong> {
        let source = self.resolve(io);
        let destination = source.destination();
        let base = absolute_parent_with_io(io, destination.path())?;
        let catalogs = search.discover(io, destination.path(), &base, config);
        let (project, flags, status) = source.read(io, config, catalogs.presets())?;
        let original = match source {
            Self::Open(path) | Self::Import(path) => Some(path),
            Self::Empty | Self::Demo => None,
        };
        Ok(IncomingSong {
            project,
            flags,
            destination,
            catalogs,
            status,
            original,
        })
    }

    fn resolve(self, io: &dyn HostIo) -> Self {
        match self {
            Self::Open(path) if io.is_external_song(&path) => Self::Import(path),
            other => other,
        }
    }

    fn destination(&self) -> DocumentPath {
        match self {
            Self::Open(path) => DocumentPath::Opened(path.clone()),
            Self::Import(path) => DocumentPath::Suggested(path.with_extension("cadence.json")),
            Self::Empty | Self::Demo => DocumentPath::Suggested("cadence-project.json".into()),
        }
    }

    fn read(
        &self,
        io: &dyn HostIo,
        config: &UserConfig,
        presets: &PresetCatalog,
    ) -> Result<(Project, LiveFlags, Option<String>)> {
        match self {
            Self::Open(path) => {
                let (project, flags) = io.load_document(path)?;
                Ok((project, flags, None))
            }
            Self::Import(path) => {
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                let Some(spec) = find_import_format_for_path(io, path) else {
                    // Let the format owner report a disabled codec before reading the file.
                    let _ = io.import_bytes_with_presets(ext, &[], "", presets)?;
                    anyhow::bail!("Unsupported import format for {}", path.display());
                };
                let bytes = io
                    .read_bounded(path, spec.max_bytes)
                    .with_context(|| format!("Failed to read external song {}", path.display()))?;
                let fallback = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(spec.label);
                let imported = io.import_bytes_with_presets(ext, &bytes, fallback, presets)?;
                Ok((
                    imported.project,
                    LiveFlags::default(),
                    Some(imported.status_line),
                ))
            }
            Self::Empty => Ok((
                Project::empty_with_config(config),
                LiveFlags::default(),
                None,
            )),
            Self::Demo => Ok((Project::demo(), LiveFlags::default(), None)),
        }
    }
}

impl App {
    /// Immediately silence all ringing voices & FX tails at the current step and clear overload latches.
    pub(super) fn apply_audio_panic(&mut self) -> Result<Outcome> {
        let mut out = self.release_all_notes();
        if self.is_any_auditioning() {
            let stopped = self.stop_audition()?;
            out.merge(stopped);
        }
        out.merge(self.stop_preview_audition_silent());
        let step = self.transport().step;
        self.pause_transport();
        if let Some(command) = self.hardware.audio_panic() {
            out.recording_command = Some(command);
        }
        out.transport.push(TransportIntent::Reset { step });
        self.set_status("Audio Panic · silenced all voices & FX tails · overload latch cleared");
        Ok(out)
    }

    pub(super) fn apply_restart_audio(&mut self) -> Result<Outcome> {
        self.hardware.restart_audio()?;
        self.set_status("Restarting audio engine stream…");
        Ok(Outcome {
            audio_restart: true,
            ..Outcome::default()
        })
    }

    pub(super) fn apply_rescan_audio(&mut self) -> Result<Outcome> {
        self.set_status("Rescanning OS audio & MIDI devices…");
        Ok(Outcome {
            audio_rescan: true,
            midi_rescan: true,
            ..Outcome::default()
        })
    }

    /// Resolve the same project-local resources for initial and in-session opens.
    /// Batch sessions use configured search paths without applying interactive
    /// settings such as the default layout or automatic take recording.
    pub fn start_session(
        source: SessionSource,
        io: Arc<dyn HostIo>,
        config: &UserConfig,
        preset_dirs: Vec<PathBuf>,
        sample_roots: SampleRoots,
    ) -> Result<Self> {
        let IncomingSong {
            project,
            flags,
            destination,
            catalogs,
            status,
            ..
        } = source.prepare(
            io.as_ref(),
            config,
            assets::PresetSearch::Directories(&preset_dirs),
        )?;
        let library =
            sample_roots.discover(io.as_ref(), destination.path(), catalogs.base(), config);
        let assets = AssetCatalogs::new(library, catalogs, preset_dirs, sample_roots);
        let preferences = preferences::Preferences::try_from(UserConfig {
            preset_dirs: config.preset_dirs.clone(),
            sample_dirs: config.sample_dirs.clone(),
            ..UserConfig::default()
        })?;
        let mut app = Self::with_assets(project, flags, destination, assets, io, preferences)?;
        app.set_config_persist_on_change(false);
        if let Some(status) = status {
            app.set_status(status);
        }
        Ok(app)
    }

    pub(super) fn apply_inspect_assets(&self) -> Outcome {
        Outcome {
            inspection: Some(InspectionReport::Assets(self.inspect_assets())),
            ..Outcome::default()
        }
    }

    pub(super) fn apply_reload_samples(&mut self) -> Outcome {
        self.assets.invalidate_samples();
        self.sync_loaded_samples();
        self.set_status(format!(
            "Reloaded samples · {} unavailable",
            self.sample_issues().len()
        ));
        Outcome {
            samples_changed: true,
            ..Outcome::default()
        }
    }

    /// Save a self-contained portable project bundle (`project.json` + copied `samples/`).
    pub(super) fn save_bundle(
        &mut self,
        target_dir: &Path,
    ) -> Result<cadence_core::store::BundleReport> {
        let bundle = self.durable_document().portable_bundle()?;
        let report = self.io.save_portable_bundle(&bundle, target_dir)?;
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

    /// Activate a loaded profile and retain pending settings on a configuration write error.
    pub(super) fn load_midi_profile_from_path(&mut self, path: &Path) -> Result<Outcome> {
        let profile = self.io.as_ref().load_midi_profile(path)?;
        let message = format!(
            "Loaded MIDI profile '{}' ({} bindings)",
            profile.name,
            profile.mappings.len()
        );
        let status = self.install_midi_profile(profile, path, message);
        self.set_status(status);
        Ok(Outcome {
            midi_feedback: self.force_midi_feedback_sync(),
            ..Outcome::default()
        })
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

    /// Interactive requests check dirty state before the document transition.
    /// Explicit host commands and confirmed requests already carry authorization.
    pub(crate) fn request_open_project(&mut self, path: PathBuf) -> Result<Outcome> {
        if !self.dirty() {
            return self.apply_load(path);
        }
        let action = if self.io.is_external_song(&path) {
            ConfirmAction::ImportExternal(path)
        } else {
            ConfirmAction::Open(path)
        };
        self.open_confirm_overlay(action);
        Ok(Outcome::default())
    }

    pub(crate) fn request_new_project(&mut self) -> Result<Outcome> {
        if !self.dirty() {
            return self.apply_new(None);
        }
        self.open_confirm_overlay(ConfirmAction::New(None));
        self.set_status("Save unsaved changes before starting a new project?");
        Ok(Outcome::default())
    }

    pub(super) fn apply_load(&mut self, path: PathBuf) -> Result<Outcome> {
        self.open_source(SessionSource::Open(path))
    }

    pub(super) fn apply_import_external(&mut self, path: PathBuf) -> Result<Outcome> {
        self.open_source(SessionSource::Import(path))
    }

    fn open_source(&mut self, source: SessionSource) -> Result<Outcome> {
        let song = source.prepare(self.io.as_ref(), self.config(), self.assets.preset_search())?;
        let out =
            self.replace_document(song.project, song.flags, song.catalogs, song.destination)?;
        if let Some(status) = song.status {
            self.set_status(status);
        }
        if let Some(path) = song.original {
            self.note_project_success(&path);
        }
        Ok(out)
    }

    pub(super) fn apply_new(&mut self, title: Option<String>) -> Result<Outcome> {
        let mut project = Project::empty_with_config(self.config());
        if let Some(title) = title {
            project.title = cadence_core::domain::SongName::new(title, "Project")?;
        }
        let untitled_path = self.document().asset_base().join("untitled.json");
        self.replace_document(
            project,
            LiveFlags::default(),
            self.assets.preset_search().discover(
                self.io.as_ref(),
                &untitled_path,
                self.document().asset_base(),
                self.config(),
            ),
            DocumentPath::Suggested(untitled_path),
        )
    }

    /// Apply an [`Action`] after verifying an optional expected document revision.
    pub fn apply_checked(
        &mut self,
        expected_revision: Option<u64>,
        action: Action,
    ) -> Result<Outcome> {
        self.check_revision(expected_revision)?;
        self.apply(action)
    }

    pub fn check_revision(&self, expected_revision: Option<u64>) -> Result<()> {
        if let Some(revision) = expected_revision {
            ensure!(
                revision == self.revision(),
                "Revision conflict: expected {revision}, current {}",
                self.revision()
            );
        }
        Ok(())
    }
}
