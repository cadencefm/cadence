//! A native chooser can complete exactly once, for the state that opened it.
use super::{ExportMode, ExportScopeKind, FileHubState, FileHubTab, SaveRow};
use crate::controller::dispatch::AssetSave;
use crate::generation::Generation;
use crate::live_session::TakeStamp;
use crate::state::OverlayStamp;
use crate::*;

/// Display parameters for the native host. These do not authorize a file operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileDialogKind {
    OpenProject,
    SaveProjectAs { default_name: String },
    SaveBundleDir,
    SaveRackPreset { default_name: String },
    SaveMidiProfile { default_name: String },
    SaveTake { default_name: String },
    ImportAsset,
    ExportWav { default_name: String },
    ExportStemsDir,
    PickSampleDir,
    PickPresetDir,
    PickWorkflowSampleFolder,
}

/// Only a consumed chooser can authorize its specific type of file write.
pub(crate) struct ChosenFile<T>(PathBuf, std::marker::PhantomData<T>);

pub(crate) enum ProjectFile {}
pub(crate) enum TakeFile {}
pub(crate) enum RackPresetFile {}
pub(crate) enum MidiProfileFile {}
pub(super) enum ExportFile {}

impl<T> ChosenFile<T> {
    fn new(path: PathBuf) -> Self {
        Self(path, std::marker::PhantomData)
    }

    pub(crate) fn into_path(self) -> PathBuf {
        self.0
    }
}

/// Return the original request to [`App::finish_file_dialog`], including on
/// cancellation. Clones refer to the same single-use permission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDialogRequest(Arc<Dialog>);

#[derive(Debug, PartialEq, Eq)]
struct Dialog {
    id: Generation,
    sheet: OverlayStamp,
    document: PersistenceStamp,
    kind: FileDialogKind,
    source: Source,
}

/// The overlay stamp protects the full sheet (including paths and edited
/// fields). A few dialog targets also depend on state outside that sheet.
#[derive(Debug, PartialEq, Eq)]
enum Source {
    Sheet,
    Rack(Option<Id>),
    Midi(Generation),
    Take(TakeStamp),
    Export {
        grooves: Generation,
        region: Option<(u32, u32)>,
        take: Option<TakeStamp>,
    },
}

impl FileDialogRequest {
    pub fn description(&self) -> &FileDialogKind {
        &self.0.kind
    }

    fn matches(&self, app: &App) -> bool {
        app.overlay_stamp().as_ref() == Some(&self.0.sheet)
            && app.durable_document().stamp() == self.0.document
            && self.0.source == self.0.kind.source(app)
    }
}

impl FileDialogKind {
    fn source(&self, app: &App) -> Source {
        match self {
            Self::SaveRackPreset { .. } | Self::OpenProject | Self::ImportAsset => {
                Source::Rack(app.active_voice_rack_id())
            }
            Self::SaveMidiProfile { .. } => Source::Midi(app.preferences().midi_generation()),
            Self::SaveTake { .. } => Source::Take(app.takes().stamp()),
            Self::ExportWav { .. } | Self::ExportStemsDir => {
                let scope = app.overlays().file_hub().map(|hub| hub.export_scope);
                Source::Export {
                    grooves: app.assets.groove_generation(),
                    region: scope
                        .filter(|s| *s == ExportScopeKind::LoopRegion)
                        .and_then(|_| app.playing_loop()),
                    take: (scope == Some(ExportScopeKind::ActiveTake)).then(|| app.takes().stamp()),
                }
            }
            Self::SaveProjectAs { .. }
            | Self::SaveBundleDir
            | Self::PickSampleDir
            | Self::PickPresetDir
            | Self::PickWorkflowSampleFolder => Source::Sheet,
        }
    }
}

impl FileHubState {
    fn dialog_kind(&self, doc: &Document) -> Result<FileDialogKind> {
        use FileDialogKind::*;
        let name = |path: &Path, fallback: &str| {
            // The pointer can open the chooser while the path field is live.
            self.editing_field
                .as_deref()
                .map_or(path, Path::new)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(fallback)
                .to_owned()
        };
        Ok(match self.tab {
            FileHubTab::Quick | FileHubTab::Browse => OpenProject,
            FileHubTab::Save => {
                let row = self.save_row().context("Select a save destination")?;
                let path = self.path_for(row, doc);
                match row {
                    SaveRow::Project | SaveRow::ProjectAs => SaveProjectAs {
                        default_name: name(path, "project.json"),
                    },
                    SaveRow::Bundle => SaveBundleDir,
                    SaveRow::Preset => SaveRackPreset {
                        default_name: name(path, "instrument.preset.json"),
                    },
                    SaveRow::MidiProfile => SaveMidiProfile {
                        default_name: name(path, "midi-profile.midi.json"),
                    },
                    SaveRow::Take => SaveTake {
                        default_name: name(path, "live.take.jsonl"),
                    },
                }
            }
            FileHubTab::Import => ImportAsset,
            FileHubTab::Export => match self.export_mode() {
                ExportMode::MasterWav => ExportWav {
                    default_name: name(Path::new(self.export_dest()), "mix.wav"),
                },
                ExportMode::MasterAndStems => ExportStemsDir,
            },
        })
    }
}

impl App {
    pub(crate) fn request_file_hub_dialog(&mut self) -> Result<Outcome> {
        let hub = self
            .overlays()
            .file_hub()
            .context("Open File Hub to choose a file")?;
        self.issue_dialog(hub.dialog_kind(self.document())?)
    }

    pub(crate) fn request_settings_directory(&mut self, kind: SettingsDirKind) -> Result<Outcome> {
        ensure!(
            matches!(self.overlays().top(), Some(ActiveOverlay::Settings)),
            "Open Settings to choose a folder"
        );
        self.issue_dialog(match kind {
            SettingsDirKind::SampleDirs => FileDialogKind::PickSampleDir,
            SettingsDirKind::PresetDirs => FileDialogKind::PickPresetDir,
        })
    }

    pub(crate) fn request_workflow_folder(&mut self) -> Result<Outcome> {
        ensure!(
            self.overlays().workflow().is_some_and(
                |draft| draft.active_field() == crate::drafts::DraftField::SampleFolder
            ),
            "Select the sample folder field first"
        );
        self.issue_dialog(FileDialogKind::PickWorkflowSampleFolder)
    }

    fn issue_dialog(&mut self, kind: FileDialogKind) -> Result<Outcome> {
        let request = FileDialogRequest(Arc::new(Dialog {
            sheet: self.overlay_stamp().context("No active dialog source")?,
            document: self.durable_document().stamp(),
            source: kind.source(self),
            kind,
            id: self.editor.overlays.start_dialog(),
        }));
        self.set_status("Opening native OS file dialog…");
        Ok(Outcome {
            file_dialog: Some(request),
            ..Outcome::default()
        })
    }

    /// Check before displaying a possibly delayed host effect. Completion
    /// checks again even if the sheet changes while the chooser is open.
    pub fn is_file_dialog_current(&self, request: &FileDialogRequest) -> bool {
        self.editor.overlays.dialog_pending(&request.0.id) && request.matches(self)
    }

    pub fn finish_file_dialog(
        &mut self,
        request: &FileDialogRequest,
        selection: Option<PathBuf>,
    ) -> Result<Outcome> {
        ensure!(
            self.editor.overlays.consume_dialog(&request.0.id) && request.matches(self),
            "File dialog expired. Reopen the chooser from the current sheet."
        );
        let Some(path) = selection else {
            self.set_status("File dialog cancelled");
            return Ok(Outcome::default());
        };
        let result = self.apply_file_selection(request.description(), path);
        self.sync_viewports();
        result
    }

    fn save_chosen_asset<T>(
        &mut self,
        path: PathBuf,
        write: impl FnOnce(ChosenFile<T>) -> Request,
    ) -> Result<Outcome> {
        let display = path.display().to_string();
        let out = self.apply(write(ChosenFile::new(path)))?;
        if let Some(hub) = self.editor.overlays.file_hub_mut() {
            hub.set_save_path(display);
        }
        Ok(out)
    }

    fn apply_file_selection(&mut self, req: &FileDialogKind, path: PathBuf) -> Result<Outcome> {
        match req {
            FileDialogKind::OpenProject | FileDialogKind::ImportAsset => {
                self.import_file_hub_asset(&path)
            }
            FileDialogKind::SaveProjectAs { .. } => self.save_chosen_project(ChosenFile::new(path)),
            FileDialogKind::SaveBundleDir => {
                let out = self.apply(Action::SaveBundle { dir: path.clone() })?;
                if let Some(hub) = self.editor.overlays.file_hub_mut() {
                    hub.set_save_path(path.display().to_string());
                }
                Ok(out)
            }
            FileDialogKind::SaveRackPreset { .. } => self.save_chosen_asset(path, |file| {
                Request::SaveAsset(AssetSave::ChosenPreset(file))
            }),
            FileDialogKind::SaveMidiProfile { .. } => self.save_chosen_asset(path, |file| {
                Request::SaveAsset(AssetSave::ChosenProfile(file))
            }),
            FileDialogKind::SaveTake { .. } => self.save_chosen_asset(path, |file| {
                Request::SaveTake(crate::perform::TakeDestination::Chosen(file))
            }),
            FileDialogKind::ExportWav { .. } => {
                self.apply_export_dialog_result(ExportMode::MasterWav, ChosenFile::new(path))
            }
            FileDialogKind::ExportStemsDir => {
                self.apply_export_dialog_result(ExportMode::MasterAndStems, ChosenFile::new(path))
            }
            FileDialogKind::PickSampleDir => self.apply(Request::Directory(
                SettingsDirKind::SampleDirs,
                preferences::DirectoryEdit::Add(path.display().to_string()),
            )),
            FileDialogKind::PickPresetDir => self.apply(Request::Directory(
                SettingsDirKind::PresetDirs,
                preferences::DirectoryEdit::Add(path.display().to_string()),
            )),
            FileDialogKind::PickWorkflowSampleFolder => self.apply_workflow_sample_folder(path),
        }
    }
}
