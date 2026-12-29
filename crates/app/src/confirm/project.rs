//! Opening, importing and starting a project share one decision to leave the current song.
use crate::*;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ProjectRequest {
    New(Option<cadence_core::domain::SongName>),
    Open(PathBuf),
    ImportExternal(PathBuf),
}

impl App {
    /// An unfinished replacement includes the Save As sheet opened from its prompt.
    pub fn project_replacement_pending(&self) -> bool {
        self.overlays().project_replacement_pending()
    }

    pub(crate) fn request_new_project(&mut self, title: Option<String>) -> Result<Outcome> {
        let title = title
            .map(|s| cadence_core::domain::SongName::new(s, "Project"))
            .transpose()?;
        self.request_project(ProjectRequest::New(title))
    }

    /// Direct actions report invalid inputs on the requesting line. Keep only
    /// the destination while waiting: Save & Open may write that same file.
    pub(crate) fn request_project_action(&mut self, request: ProjectRequest) -> Result<Outcome> {
        let request = match request {
            ProjectRequest::Open(path) if self.is_external_song(&path) => {
                ProjectRequest::ImportExternal(path)
            }
            request => request,
        };
        if self.dirty() {
            self.read_project(&request)?;
        }
        self.request_project(request)
    }

    pub(crate) fn is_external_song(&self, path: &Path) -> bool {
        find_import_format_for_path(self.io().as_ref(), path).is_some()
            || self.io().is_known_import_path(path)
    }

    pub(crate) fn request_project(&mut self, request: ProjectRequest) -> Result<Outcome> {
        ensure!(
            !self.in_confirm_mode() && !self.project_replacement_pending(),
            "Resolve the current confirmation before replacing the project"
        );
        if self.dirty() {
            self.open_confirm_overlay(ConfirmAction::Project(request));
            self.set_status("Unsaved changes · save, discard or cancel before changing projects");
            return Ok(Outcome::default());
        }
        self.install_project(request)
    }

    fn read_project(
        &self,
        request: &ProjectRequest,
    ) -> Result<(Project, LiveFlags, Option<String>)> {
        match request {
            ProjectRequest::New(title) => {
                let mut project = Project::empty_with_config(self.preferences().get());
                if let Some(title) = title {
                    project.title = title.clone();
                }
                Ok((project, LiveFlags::default(), None))
            }
            ProjectRequest::Open(path) => {
                let (project, flags) = load_document_with_io(self.io().as_ref(), path)?;
                Ok((project, flags, None))
            }
            ProjectRequest::ImportExternal(path) => {
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                let Some(spec) = crate::find_import_format_for_path(self.io().as_ref(), path)
                else {
                    // Surface the host's format-specific disabled-feature or unsupported-format error.
                    let _ = self
                        .io()
                        .import_bytes_with_presets(ext, &[], "", self.presets())?;
                    anyhow::bail!("Unsupported import format for {}", path.display());
                };
                let bytes = self
                    .io()
                    .read_bounded(path, spec.max_bytes)
                    .with_context(|| format!("Failed to read external song {}", path.display()))?;
                let fallback = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(spec.label);
                let imported =
                    self.io()
                        .import_bytes_with_presets(ext, &bytes, fallback, self.presets())?;
                Ok((
                    imported.project,
                    LiveFlags::default(),
                    Some(imported.status_line),
                ))
            }
        }
    }

    /// A new song starts beside the one before it, but never among the shipped examples.
    fn new_song_folder(&self) -> PathBuf {
        let place = |dir: &Path| crate::host_io::canonical_location(self.io().as_ref(), dir);
        let examples = self.io().bundled_examples_dir().map(|dir| place(&dir));
        let shipped = |dir: &Path| {
            let examples = examples.as_ref();
            examples.is_some_and(|examples| place(dir).starts_with(examples))
        };
        let beside = self.doc().asset_base();
        let elsewhere = [self.io().current_dir().ok(), self.io().home_dir()];
        let mut folders = std::iter::once(beside.clone()).chain(elsewhere.into_iter().flatten());
        folders
            // Opened from the Dock, the current folder is the top of the disk.
            .find(|dir| dir.parent().is_some() && !shipped(dir))
            .unwrap_or_else(|| beside.clone())
    }

    pub(super) fn install_project(&mut self, request: ProjectRequest) -> Result<Outcome> {
        let (project, flags, status) = self.read_project(&request)?;
        let (base, path) = match &request {
            ProjectRequest::New(_) => {
                let folder = self.new_song_folder();
                let path = DocumentPath::Suggested(folder.join("untitled.json"));
                (folder, path)
            }
            ProjectRequest::Open(path) => (
                absolute_parent_with_io(self.io().as_ref(), path)?,
                DocumentPath::Native(path.clone()),
            ),
            ProjectRequest::ImportExternal(path) => (
                absolute_parent_with_io(self.io().as_ref(), path)?,
                DocumentPath::Suggested(path.with_extension("cadence.json")),
            ),
        };
        let out = self.replace_document(project, flags, base, path)?;
        if let Some(status) = status {
            self.set_status(status);
        }
        if let ProjectRequest::Open(path) | ProjectRequest::ImportExternal(path) = request {
            self.note_project_success(&path);
        }
        Ok(out)
    }
}
