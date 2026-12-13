//! Session composition and public entry points.
use super::*;

pub(crate) mod dispatch;
pub(crate) mod editor;
pub(crate) mod hardware;
use dispatch::playback;

/// Coordinates the independent song, editor and device lifetimes.
pub struct App {
    playback: playback::Playback,
    editor: editor::Editor,
    hardware: hardware::Hardware,
    io: Arc<dyn HostIo>,
    assets: AssetCatalogs,
    feedback: feedback::Feedback,
}

impl App {
    /// Construct a pure in-memory session backed by [`MemoryHostIo`] with zero OS filesystem reads.
    pub fn new_in_memory(project: Project, save_path: PathBuf) -> Result<Self> {
        Self::new_in_memory_with_flags(project, LiveFlags::default(), save_path)
    }

    /// Construct a pure in-memory session with explicit [`LiveFlags`] and zero OS filesystem reads.
    pub fn new_in_memory_with_flags(
        project: Project,
        flags: LiveFlags,
        save_path: PathBuf,
    ) -> Result<Self> {
        let root = save_path
            .parent()
            .filter(|p| p.is_absolute() && !p.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/virtual"));
        let io = Arc::new(crate::host_io::MemoryHostIo::new(root));
        let project_dir = absolute_parent_with_io(io.as_ref(), &save_path)?;
        let library = SampleLibrary::empty_virtual(project_dir);
        Self::with_host_io(project, flags, DocumentPath::Opened(save_path), library, io)
    }

    /// Construct a pure session backed by an injected [`HostIo`] and empty sample roots
    /// (zero OS filesystem reads when paired with [`MemoryHostIo`]).
    pub fn new_with_host_io(
        project: Project,
        save_path: PathBuf,
        io: Arc<dyn HostIo>,
    ) -> Result<Self> {
        let project_dir = absolute_parent_with_io(io.as_ref(), &save_path)?;
        let library = SampleLibrary::empty_virtual(project_dir);
        Self::with_host_io(
            project,
            LiveFlags::default(),
            DocumentPath::Suggested(save_path),
            library,
            io,
        )
    }

    /// Full constructor injecting [`HostIo`] alongside explicit `LiveFlags` and `SampleLibrary`.
    pub fn with_host_io(
        project: Project,
        flags: LiveFlags,
        destination: DocumentPath,
        library: SampleLibrary,
        io: Arc<dyn HostIo>,
    ) -> Result<Self> {
        let asset_base = match library.project_directory() {
            Some(dir) => PathBuf::from(dir),
            None => io.current_dir()?,
        };
        let preferences = preferences::Preferences::default();
        let catalogs = state::PresetSearch::Directories(&[]).discover(
            io.as_ref(),
            destination.path(),
            &asset_base,
            preferences.get(),
        );
        let assets = AssetCatalogs::new(
            library,
            catalogs,
            Vec::new(),
            SampleRoots::Configured(Vec::new()),
        );
        Self::with_assets(project, flags, destination, assets, io, preferences)
    }

    pub(crate) fn with_assets(
        project: Project,
        flags: LiveFlags,
        destination: DocumentPath,
        assets: AssetCatalogs,
        io: Arc<dyn HostIo>,
        preferences: preferences::Preferences,
    ) -> Result<Self> {
        let asset_base = assets.current().base().to_owned();
        let groove_bank = assets.current().compiled_bank();
        let doc = Document::new(
            project,
            flags,
            destination,
            asset_base,
            Arc::clone(&groove_bank),
        )?;
        let playback = playback::Playback::new(doc, preferences.get().auto_record_takes)?;
        let editor = editor::Editor::new(playback.document().project());
        let mut app = Self {
            playback,
            editor,
            hardware: hardware::Hardware::new(preferences),
            io,
            assets,
            feedback: Default::default(),
        };
        app.sync_loaded_samples();
        app.normalize_focus();
        app.select_at_cursor();
        Ok(app)
    }

    pub(crate) fn projected_status(&self) -> String {
        self.feedback
            .projected_status(self.capture(), self.takes(), self.ready())
    }

    pub(crate) fn clear_status(&mut self) {
        self.feedback.clear();
    }

    pub(crate) fn append_status(&mut self, suffix: &str) {
        self.feedback.append(suffix);
    }

    /// Publish a transient message from a command or host event.
    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.feedback.show(msg.into());
    }

    pub fn status(&self) -> &str {
        self.feedback.status(self.capture(), self.takes())
    }

    pub fn prepend_status_warning(&mut self, warning: impl Into<String>) {
        self.feedback.prepend_warning(warning.into());
    }

    pub fn assets(&self) -> &AssetCatalogs {
        &self.assets
    }

    #[cfg(test)]
    pub(crate) fn install_decoded(
        &mut self,
        key: cadence_core::rack::ModuleSampleKey,
        sample: Arc<SampleData>,
    ) {
        self.assets.install_decoded(key, sample);
    }

    /// Read-only access to the injected [`HostIo`] implementation.
    pub fn host_io(&self) -> &dyn HostIo {
        self.io.as_ref()
    }

    pub fn sync_loaded_samples(&mut self) {
        self.assets
            .sync_score(self.playback.document().compiled(), self.io.as_ref());
    }

    pub fn prepare_take_samples(
        &mut self,
        scores: &[(u64, ScoreWindow)],
    ) -> Result<Vec<SampleBank>> {
        let report = self.assets.take_samples(scores, self.io.as_ref());
        report
            .ensure_ready()
            .context("Take needs unavailable samples. Open it with --project in its folder")?;
        Ok(report.segments)
    }

    pub(crate) fn resolve_library_sample_path(&self, locator: &str) -> Option<PathBuf> {
        self.assets.resolve_sample_path(self.io.as_ref(), locator)
    }
    pub fn sample_bank(&self) -> SampleBank {
        self.assets.resolved().bank()
    }
    pub fn sample_issues(&self) -> &[SampleIssue] {
        self.assets.resolved().issues()
    }
    pub fn required_sample_issues(&self) -> Vec<&SampleIssue> {
        self.assets
            .resolved()
            .required_issues(self.playback.document().compiled())
    }
    pub fn ready(&self) -> bool {
        self.required_sample_issues().is_empty()
    }
    pub fn ensure_samples_ready(&self) -> Result<()> {
        self.assets
            .resolved()
            .ensure_ready(self.playback.document().compiled())
    }
    pub fn rack_sample(
        &self,
        sample_key: cadence_core::rack::ModuleSampleKey,
    ) -> Option<&Arc<SampleData>> {
        self.assets.resolved().sample(sample_key)
    }

    pub(crate) fn reload_presets_with_status(&mut self) -> usize {
        self.reload_presets();
        let total = self.presets().entries().len();
        self.feedback.show(format!(
            "Reloaded {total} Rack preset{}",
            if total == 1 { "" } else { "s" }
        ));
        total
    }

    pub(crate) fn reload_sample_library_from_config(&mut self) {
        self.assets.rediscover_samples(
            self.io.as_ref(),
            self.playback.document().save_path(),
            self.hardware.config(),
        );
        self.sync_loaded_samples();
    }

    /// Single authoritative dirty-checked quit flow shared by Action Palette,
    /// OS window close (`CloseRequested`), and macOS `Cmd+Q` / `Cmd+W`.
    pub fn request_quit(&mut self) -> Outcome {
        if self.offer_recording_recovery() {
            return Outcome::default();
        }
        if let Err(error) = self.recording().require_inactive() {
            self.feedback.show(error.to_string());
            return Outcome::default();
        }
        let mut out = match self.cancel_active_preview_browser() {
            Ok(out) => out,
            Err(error) => {
                self.feedback
                    .show(format!("Cannot close preview: {error:#}"));
                return Outcome::default();
            }
        };
        self.dismiss_transient_modals();
        out.merge(self.release_held());
        if let Err(error) = self.takes().require_saved_recovery() {
            self.feedback.show(format!("{error:#}"));
        } else if self.dirty() {
            self.open_confirm_overlay(ConfirmAction::Quit);
        } else if let Err(error) = self.finish_take_for_exit() {
            self.feedback.show(format!("{error:#}"));
        } else {
            out.quit = true;
        }
        out
    }
}
