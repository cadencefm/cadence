//! A native chooser can complete exactly once, for the state that opened it.
use super::{export, ExportMode, ExportScopeKind, FileHubState, FileHubTab, Operation, SaveRow};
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
pub(in crate::controller) enum ExportFile {}

impl<T> ChosenFile<T> {
    fn new(path: PathBuf) -> Self {
        Self(path, std::marker::PhantomData)
    }

    pub(crate) fn into_path(self) -> PathBuf {
        self.0
    }
}

/// Clones refer to the same single-use permission. A cancellation consumes it too.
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

/// Narrow outcome of completing a native host file chooser.
pub(in crate::controller) enum DialogOutcome {
    Cancelled,
    File(Operation),
    SaveBundle(PathBuf),
    Setting(preferences::Change),
    SampleFolder(PathBuf),
}

impl FileDialogRequest {
    pub fn description(&self) -> &FileDialogKind {
        &self.0.kind
    }

    pub fn complete(&self, path: Option<PathBuf>) -> SessionOp {
        SessionOp::FileSelection {
            request: self.clone(),
            path,
        }
    }

    pub(in crate::controller) fn current(
        &self,
        stack: &OverlayStack,
        context: &DialogContext,
    ) -> bool {
        stack.dialog_pending(&self.0.id) && self.matches(stack, context)
    }

    fn matches(&self, stack: &OverlayStack, c: &DialogContext) -> bool {
        c.sheet.as_ref() == Some(&self.0.sheet)
            && c.document == self.0.document
            && self.0.source == self.0.kind.source(stack, c)
    }

    pub(in crate::controller) fn consume(
        &self,
        stack: &mut OverlayStack,
        context: &DialogContext,
        path: Option<PathBuf>,
    ) -> Result<DialogOutcome> {
        ensure!(
            stack.consume_dialog(&self.0.id) && self.matches(stack, context),
            "File dialog expired. Reopen the chooser from the current sheet."
        );
        let Some(path) = path else {
            return Ok(DialogOutcome::Cancelled);
        };
        use FileDialogKind::*;
        Ok(match self.description() {
            OpenProject | ImportAsset => DialogOutcome::File(Operation::Import(path)),
            SaveProjectAs { .. } => {
                DialogOutcome::File(Operation::ChosenProject(ChosenFile::new(path)))
            }
            SaveBundleDir => DialogOutcome::SaveBundle(path),
            SaveRackPreset { .. } => DialogOutcome::File(Operation::SaveAsset(
                AssetSave::ChosenPreset(ChosenFile::new(path)),
            )),
            SaveMidiProfile { .. } => DialogOutcome::File(Operation::SaveAsset(
                AssetSave::ChosenProfile(ChosenFile::new(path)),
            )),
            SaveTake { .. } => DialogOutcome::File(Operation::SaveTake(
                crate::perform::TakeDestination::Chosen(ChosenFile::new(path)),
            )),
            ExportWav { .. } | ExportStemsDir => {
                let hub = stack.file_hub().context("Export sheet closed")?;
                let mode = if matches!(self.description(), ExportWav { .. }) {
                    ExportMode::MasterWav
                } else {
                    ExportMode::MasterAndStems
                };
                DialogOutcome::File(Operation::Export(export::Export::from_hub(
                    hub,
                    mode,
                    export::Destination::Chosen(ChosenFile::new(path)),
                )))
            }
            PickSampleDir | PickPresetDir => {
                let kind = if matches!(self.description(), PickSampleDir) {
                    SettingsDirKind::SampleDirs
                } else {
                    SettingsDirKind::PresetDirs
                };
                DialogOutcome::Setting(preferences::Change::Directory(
                    kind,
                    preferences::DirectoryEdit::Add(path.display().to_string()),
                ))
            }
            PickWorkflowSampleFolder => DialogOutcome::SampleFolder(path),
        })
    }
}

pub(in crate::controller) struct DialogContext {
    pub(in crate::controller) sheet: Option<OverlayStamp>,
    pub(in crate::controller) document: PersistenceStamp,
    pub(in crate::controller) rack: Option<Id>,
    pub(in crate::controller) midi: Generation,
    pub(in crate::controller) take: TakeStamp,
    pub(in crate::controller) grooves: Generation,
    pub(in crate::controller) region: Option<(u32, u32)>,
}

pub(in crate::controller) enum DialogTarget {
    Hub,
    Settings(SettingsDirKind),
    Workflow,
}

impl DialogTarget {
    pub(in crate::controller::editor) fn issue(
        self,
        stack: &mut OverlayStack,
        doc: &Document,
        c: DialogContext,
    ) -> Result<FileDialogRequest> {
        let kind = match self {
            Self::Hub => stack
                .file_hub()
                .context("Open File Hub to choose a file")?
                .dialog_kind(doc)?,
            Self::Settings(kind) => {
                ensure!(
                    matches!(stack.top(), Some(ActiveOverlay::Settings)),
                    "Open Settings to choose a folder"
                );
                match kind {
                    SettingsDirKind::SampleDirs => FileDialogKind::PickSampleDir,
                    SettingsDirKind::PresetDirs => FileDialogKind::PickPresetDir,
                }
            }
            Self::Workflow => {
                ensure!(
                    stack.workflow().is_some_and(
                        |draft| draft.active_field() == crate::drafts::DraftField::SampleFolder
                    ),
                    "Select the sample folder field first"
                );
                FileDialogKind::PickWorkflowSampleFolder
            }
        };
        let source = kind.source(stack, &c);
        Ok(FileDialogRequest(Arc::new(Dialog {
            sheet: c.sheet.context("No active dialog source")?,
            document: c.document,
            source,
            kind,
            id: stack.start_dialog(),
        })))
    }
}

impl FileDialogKind {
    fn source(&self, stack: &OverlayStack, c: &DialogContext) -> Source {
        match self {
            Self::SaveRackPreset { .. } | Self::OpenProject | Self::ImportAsset => {
                Source::Rack(c.rack)
            }
            Self::SaveMidiProfile { .. } => Source::Midi(c.midi.clone()),
            Self::SaveTake { .. } => Source::Take(c.take),
            Self::ExportWav { .. } | Self::ExportStemsDir => {
                let scope = stack.file_hub().map(|h| h.export_scope);
                Source::Export {
                    grooves: c.grooves.clone(),
                    region: c
                        .region
                        .filter(|_| scope == Some(ExportScopeKind::LoopRegion)),
                    take: (scope == Some(ExportScopeKind::ActiveTake)).then_some(c.take),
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

impl FileHubState {
    pub(in crate::controller::editor) fn accept_dialog_path(&mut self, path: &Path) {
        let display = path.display().to_string();
        match self.tab {
            FileHubTab::Save => self.set_save_path(display),
            FileHubTab::Export => {
                self.editing_field = None;
                self.editing_export = false;
                self.set_export_dest(display)
            }
            _ => {}
        }
    }
}
