//! The session, and the only code that can change the song.
//!
//! Each field is an owner with private state of its own. Other modules read an owner
//! through its accessor and change it through that owner's operations. A change to the
//! document must also reach undo, playback and the take in progress, so it goes through a
//! transition in [`song`].
//!
//! The `_mut` handles lend a whole owner, which is more than ARCHITECTURE.md allows. Give
//! a new caller an operation on the owner instead of another use of a handle.
use super::*;

pub(crate) mod document;
mod song;

/// Public session facade. Each field owns its transitions behind a module boundary.
pub struct App {
    doc: Document,
    io: Arc<dyn HostIo>,
    input: Input,
    workspace: WorkspaceController,
    overlays: OverlayStack,
    preferences: preferences::Preferences,
    session: LiveSession,
    capture: CaptureSession,
    feedback: feedback::Feedback,
    assets: AssetCatalogs,
}

/// The owners that are changed together, for changing one while reading another. The
/// song is read-only here too.
pub(crate) struct Owners<'a> {
    pub(crate) doc: &'a Document,
    pub(crate) io: &'a Arc<dyn HostIo>,
    pub(crate) workspace: &'a mut WorkspaceController,
    pub(crate) overlays: &'a mut OverlayStack,
    pub(crate) preferences: &'a mut preferences::Preferences,
    pub(crate) session: &'a mut LiveSession,
    pub(crate) feedback: &'a mut feedback::Feedback,
    pub(crate) assets: &'a mut AssetCatalogs,
}

impl App {
    pub(crate) fn owners(&mut self) -> Owners<'_> {
        Owners {
            doc: &self.doc,
            io: &self.io,
            workspace: &mut self.workspace,
            overlays: &mut self.overlays,
            preferences: &mut self.preferences,
            session: &mut self.session,
            feedback: &mut self.feedback,
            assets: &mut self.assets,
        }
    }

    pub(super) fn initialize(
        project: Project,
        flags: LiveFlags,
        save_path: DocumentPath,
        library: SampleLibrary,
        io: Arc<dyn HostIo>,
    ) -> Result<Self> {
        let project_for_live = project.clone();
        let flags_for_live = flags.clone();
        let asset_base = match library.project_directory() {
            Some(dir) => PathBuf::from(dir),
            None => io.current_dir()?,
        };
        let preferences = preferences::Preferences::default();
        let assets = AssetCatalogs::discover(
            library,
            io.as_ref(),
            save_path.path(),
            &asset_base,
            preferences.get(),
        );
        let groove_bank = assets.filter_grooves().compiled_bank();
        let doc = Document::new(
            project,
            flags,
            save_path,
            asset_base,
            Arc::clone(&groove_bank),
        )?;
        let mut live =
            cadence_core::live::Performance::new_with_flags(&project_for_live, flags_for_live);
        let audio_score =
            live.compile_with_grooves(doc.project(), doc.flags(), None, groove_bank)?;
        let workspace = WorkspaceController::new(doc.project());
        let mut app = Self {
            doc,
            io,
            input: Input::default(),
            workspace,
            overlays: OverlayStack::default(),
            session: LiveSession::new(live, audio_score, preferences.get().auto_record_takes),
            preferences,
            capture: CaptureSession::default(),
            feedback: Default::default(),
            assets,
        };
        app.sync_loaded_samples();
        app.normalize_focus();
        app.select_at_cursor();
        Ok(app)
    }

    /// The song, its undo history and where it is saved. It changes only through [`song`].
    pub(crate) fn doc(&self) -> &Document {
        &self.doc
    }

    /// Files and folders, as the host provides them.
    pub(crate) fn io(&self) -> &Arc<dyn HostIo> {
        &self.io
    }

    /// Held keys, drags and the Studio or Jam layout.
    pub(crate) fn input(&self) -> &Input {
        &self.input
    }

    /// What is selected and how each Lens is laid out.
    pub(crate) fn workspace(&self) -> &WorkspaceController {
        &self.workspace
    }

    /// The popups and sheets that are open, topmost last.
    pub(crate) fn overlays(&self) -> &OverlayStack {
        &self.overlays
    }

    /// Settings that outlive the project.
    pub(crate) fn preferences(&self) -> &preferences::Preferences {
        &self.preferences
    }

    /// Playback, live values and the take in progress.
    pub(crate) fn session(&self) -> &LiveSession {
        &self.session
    }

    /// MIDI and audio coming in.
    pub(crate) fn capture(&self) -> &CaptureSession {
        &self.capture
    }

    /// The status line.
    pub(crate) fn feedback(&self) -> &feedback::Feedback {
        &self.feedback
    }

    /// Sounds, presets and grooves available to the project.
    pub fn assets(&self) -> &AssetCatalogs {
        &self.assets
    }

    pub(crate) fn input_mut(&mut self) -> &mut Input {
        &mut self.input
    }

    pub(crate) fn workspace_mut(&mut self) -> &mut WorkspaceController {
        &mut self.workspace
    }

    pub(crate) fn overlays_mut(&mut self) -> &mut OverlayStack {
        &mut self.overlays
    }

    pub(crate) fn preferences_mut(&mut self) -> &mut preferences::Preferences {
        &mut self.preferences
    }

    pub(crate) fn session_mut(&mut self) -> &mut LiveSession {
        &mut self.session
    }

    pub(crate) fn capture_mut(&mut self) -> &mut CaptureSession {
        &mut self.capture
    }

    pub(crate) fn feedback_mut(&mut self) -> &mut feedback::Feedback {
        &mut self.feedback
    }

    pub(crate) fn assets_mut(&mut self) -> &mut AssetCatalogs {
        &mut self.assets
    }
}
