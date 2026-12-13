//! The active confirmation owns its available responses. The keyboard and
//! pointer select a response without reproducing its save or discard policy.
use crate::commands::ConfirmVerb;
use crate::controller::dispatch::playback::assets::publication::PendingAsset;
use crate::controller::hardware::MappingReview;
use crate::document::{GrooveExport, PendingProjectReplace};
use crate::{Document, Id, MaterialEdit, RackOp, ScoreEdit, SessionOp, SongOp, TakeSession};
use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::Arc;

pub(crate) enum TakeDisposition {
    Save,
    Discard,
}

/// A single-use continuation issued only by an accepted Save and Continue choice.
#[derive(Debug)]
pub(crate) struct AfterProjectSave(ConfirmAction);

/// A single-use approval tied to the plan presented in the active confirmation.
pub(crate) struct ApprovedReplacement<T>(Arc<T>);
pub(crate) type ApprovedGrooveExport = ApprovedReplacement<GrooveExport>;

impl<T> ApprovedReplacement<T> {
    pub(crate) fn plan(&self) -> &T {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ConfirmAction {
    Quit,
    ReplaceProject(Arc<PendingProjectReplace>, crate::PersistenceStamp),
    ReplaceGrooveBank(Arc<GrooveExport>),
    ReplaceAsset(Arc<PendingAsset>),
    New(Option<String>),
    Open(PathBuf),
    ImportExternal { path: PathBuf, label: &'static str },
    Take(Arc<crate::live_session::PendingTake>),
    RecoverRecording(crate::RecordingWrite),
    DeleteRack(Id),
    DeleteEffect(Id),
    DeleteNode(Id),
    DeleteLane(Id),
    DeleteSection(Id),
    MidiMappings(Arc<MappingReview>),
}

#[derive(Clone, Copy)]
enum Response {
    Proceed(&'static str),
    SaveProject(&'static str),
    SaveProjectAs,
    SaveTake,
    RetryRecording,
    Cancel,
}

impl Response {
    fn label(self) -> &'static str {
        match self {
            Self::Proceed(label) | Self::SaveProject(label) => label,
            Self::SaveTake => "Save Take & Load",
            Self::RetryRecording => "Retry Save",
            Self::SaveProjectAs => "Save As…",
            Self::Cancel => "Cancel",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Choices {
    pub(crate) confirm: &'static str,
    save: Option<Response>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ConfirmButton {
    pub verb: ConfirmVerb,
    pub label: &'static str,
    pub tone: crate::view::OverlayButtonTone,
    pub emphasized: bool,
    pub accepts_default: bool,
}

impl Choices {
    fn resolve(self, verb: ConfirmVerb) -> Option<Response> {
        match verb {
            // An asynchronous recording error can interrupt another key sequence.
            // Its default can retry the write, never discard the captured sound.
            ConfirmVerb::AcceptDefault if matches!(self.save, Some(Response::RetryRecording)) => {
                self.save
            }
            ConfirmVerb::SaveAndContinue => self.save,
            ConfirmVerb::AcceptDefault | ConfirmVerb::Confirm => {
                Some(Response::Proceed(self.confirm))
            }
            ConfirmVerb::Cancel => Some(Response::Cancel),
        }
    }

    pub(crate) fn label(self, verb: ConfirmVerb) -> Option<&'static str> {
        self.resolve(verb).map(Response::label)
    }

    /// Authoritative ordered action buttons shared by projection and pointer activation.
    pub(crate) fn buttons(self) -> Vec<ConfirmButton> {
        let mut out = Vec::with_capacity(3);
        if let Some(save) = self.save {
            let retry = matches!(save, Response::RetryRecording);
            out.push(ConfirmButton {
                verb: ConfirmVerb::SaveAndContinue,
                label: save.label(),
                tone: crate::view::OverlayButtonTone::Primary,
                emphasized: true,
                accepts_default: retry,
            });
            out.push(ConfirmButton {
                verb: ConfirmVerb::Confirm,
                label: self.confirm,
                tone: crate::view::OverlayButtonTone::Destructive,
                emphasized: false,
                accepts_default: !retry,
            });
        } else {
            out.push(ConfirmButton {
                verb: ConfirmVerb::Confirm,
                label: self.confirm,
                tone: crate::view::OverlayButtonTone::Destructive,
                emphasized: true,
                accepts_default: true,
            });
        }
        out.push(ConfirmButton {
            verb: ConfirmVerb::Cancel,
            label: Response::Cancel.label(),
            tone: crate::view::OverlayButtonTone::Neutral,
            emphasized: false,
            accepts_default: false,
        });
        out
    }

    pub(crate) fn button_verb(self, index: usize) -> Option<ConfirmVerb> {
        self.buttons().get(index).map(|button| button.verb)
    }

    pub(crate) fn button_views(self) -> Vec<crate::view::OverlayButtonView> {
        self.buttons()
            .into_iter()
            .map(|button| crate::view::OverlayButtonView {
                label: button.label.into(),
                compact_label: None,
                shortcut: crate::commands::confirm_button_shortcut(
                    button.verb,
                    button.accepts_default,
                ),
                tone: button.tone,
                emphasized: button.emphasized,
            })
            .collect()
    }
}

impl ConfirmAction {
    pub(crate) fn choices(&self, doc: &Document, takes: &TakeSession) -> Choices {
        let single = |confirm| Choices {
            confirm,
            save: None,
        };
        let project = |clean, discard, save| {
            if doc.dirty() {
                Choices {
                    confirm: discard,
                    save: Some(if doc.is_untitled() {
                        Response::SaveProjectAs
                    } else {
                        Response::SaveProject(save)
                    }),
                }
            } else {
                single(clean)
            }
        };
        match self {
            Self::Quit => project("Quit", "Discard & Quit", "Save & Quit"),
            Self::New(_) => project("New Project", "Discard & New", "Save & New"),
            Self::Open(_) => project("Open", "Discard & Open", "Save & Open"),
            Self::ImportExternal { .. } => project("Import", "Discard & Import", "Save & Import"),
            Self::ReplaceProject(..) | Self::ReplaceGrooveBank(_) | Self::ReplaceAsset(_) => {
                single("Replace")
            }
            Self::Take(pending) if !pending.loading() => single("Discard Take"),
            Self::Take(_) if takes.needs_confirmation() => Choices {
                confirm: "Discard Take & Load",
                save: Some(Response::SaveTake),
            },
            Self::Take(_) => single("Load Take"),
            Self::RecoverRecording(_) => Choices {
                confirm: "Discard Recording",
                save: Some(Response::RetryRecording),
            },
            Self::DeleteRack(_)
            | Self::DeleteEffect(_)
            | Self::DeleteNode(_)
            | Self::DeleteLane(_)
            | Self::DeleteSection(_) => single("Delete"),
            Self::MidiMappings(plan) => single(plan.label()),
        }
    }
}

/// A confirmation can only approve work that was offered by the active sheet.
pub(crate) enum Decision {
    Cancel,
    Save(AfterProjectSave),
    Session(SessionOp),
    Author(SongOp),
    Quit,
    ReplaceProject(ApprovedReplacement<PendingProjectReplace>),
    ReplaceGrooves(ApprovedGrooveExport),
    ReplaceAsset(ApprovedReplacement<PendingAsset>),
    Take(
        ApprovedReplacement<crate::live_session::PendingTake>,
        TakeDisposition,
    ),
    Retry(crate::RecordingWrite),
    DiscardRecording(ApprovedReplacement<crate::RecordingWrite>),
    MidiMappings(ApprovedReplacement<MappingReview>),
}

impl crate::state::OverlayStack {
    pub(crate) fn confirm_choices(&self, doc: &Document, takes: &TakeSession) -> Option<Choices> {
        Some(self.confirm()?.choices(doc, takes))
    }

    pub(crate) fn decide(
        &mut self,
        verb: ConfirmVerb,
        durable: &crate::DurableDocument<'_>,
        takes: &TakeSession,
    ) -> Result<Option<Decision>> {
        let Some(response) = self
            .confirm_choices(durable.document(), takes)
            .and_then(|choices| choices.resolve(verb))
        else {
            return Ok(None);
        };
        let action = self.take_confirm().context("Confirmation expired")?;
        let decision = match response {
            Response::Cancel => Decision::Cancel,
            Response::SaveProject(_) | Response::SaveProjectAs => {
                Decision::Save(AfterProjectSave(action))
            }
            Response::SaveTake => {
                let ConfirmAction::Take(pending) = action else {
                    anyhow::bail!("Take confirmation expired")
                };
                Decision::Take(ApprovedReplacement(pending), TakeDisposition::Save)
            }
            Response::RetryRecording => {
                let ConfirmAction::RecoverRecording(ticket) = action else {
                    anyhow::bail!("Recording confirmation expired")
                };
                Decision::Retry(ticket)
            }
            Response::Proceed(_) => action.proceed(durable)?,
        };
        Ok(Some(decision))
    }
}

impl AfterProjectSave {
    pub(crate) fn resume(self, durable: &crate::DurableDocument<'_>) -> Result<Decision> {
        self.0.proceed(durable)
    }
}

impl ConfirmAction {
    fn proceed(self, durable: &crate::DurableDocument<'_>) -> Result<Decision> {
        Ok(match self {
            Self::ReplaceGrooveBank(plan) => Decision::ReplaceGrooves(ApprovedReplacement(plan)),
            Self::ReplaceAsset(plan) => Decision::ReplaceAsset(ApprovedReplacement(plan)),
            Self::RecoverRecording(ticket) => {
                Decision::DiscardRecording(ApprovedReplacement(Arc::new(ticket)))
            }
            Self::ReplaceProject(pending, expected) => {
                anyhow::ensure!(
                    durable.stamp() == expected,
                    "Project changed. Review the save destination again."
                );
                Decision::ReplaceProject(ApprovedReplacement(pending))
            }
            Self::Quit => Decision::Quit,
            Self::New(title) => Decision::Session(SessionOp::New { title }),
            Self::Open(path) => Decision::Session(SessionOp::Open { path }),
            Self::ImportExternal { path, .. } => {
                Decision::Session(SessionOp::ImportExternal { path })
            }
            Self::Take(pending) => {
                Decision::Take(ApprovedReplacement(pending), TakeDisposition::Discard)
            }
            Self::DeleteRack(rack) => Decision::Author(RackOp::DeleteRack { rack }.into()),
            Self::DeleteEffect(device) => Decision::Author(RackOp::DeleteEffect { device }.into()),
            Self::DeleteNode(node) => Decision::Author(MaterialEdit::DeleteNode { node }.into()),
            Self::DeleteLane(lane) => Decision::Author(ScoreEdit::DeleteLane { lane }.into()),
            Self::DeleteSection(section) => {
                Decision::Author(ScoreEdit::DeleteSection { section }.into())
            }
            Self::MidiMappings(plan) => Decision::MidiMappings(ApprovedReplacement(plan)),
        })
    }

    pub(crate) fn prompt(
        &self,
        document: &Document,
        takes: &TakeSession,
    ) -> (&'static str, String) {
        let action = self;
        let choices = self.choices(document, takes);
        let project = |operation: &str, clean: (&'static str, String)| {
            match choices.save {
            Some(Response::SaveProjectAs) => (
                "UNSAVED MATERIAL",
                format!("Unsaved changes in this untitled project will be lost.\nChoose Save As… before {operation}."),
            ),
            Some(Response::SaveProject(_)) => (
                "UNSAVED MATERIAL",
                format!("Unsaved changes will be lost.\nSave before {operation}, or discard them?"),
            ),
            _ => clean,
        }
        };
        match action {
            ConfirmAction::RecoverRecording(_) => (
                "UNSAVED AUDIO RECORDING",
                "Audio is held in memory. Retry saves to an unused name.\nCancel keeps the recording. Discard permanently clears it.".into(),
            ),
            ConfirmAction::Quit => project("quitting", ("QUIT CADENCE", "Quit Cadence now?".into())),
            ConfirmAction::ReplaceGrooveBank(plan) => ("REPLACE GROOVE BANK FILE", plan.prompt()),
            ConfirmAction::ReplaceAsset(plan) => plan.prompt(),
            ConfirmAction::ReplaceProject(pending, _) => (
                "REPLACE PROJECT FILE",
                format!("Replace the existing file?\n{}", pending.path.display()),
            ),
            ConfirmAction::New(_) => project(
                "starting a new project", ("NEW PROJECT", "Start a fresh blank project?".into()),
            ),
            ConfirmAction::Open(_) => project(
                "opening another project", ("OPEN PROJECT", "Open the selected project?".into()),
            ),
            ConfirmAction::ImportExternal { label, .. } => {
                project(&format!("importing {label}"), ("IMPORT", format!("Import {label} into a new project?")))
            }
            ConfirmAction::Take(pending) if !pending.loading() => (
                "DISCARD TAKE",
                "Discard this unsaved take and its marks?".into(),
            ),
            ConfirmAction::Take(_) if matches!(choices.save, Some(Response::SaveTake)) => (
                "UNSAVED TAKE",
                "The current take has not been saved.\nSave the take before loading, or discard it and load?"
                    .into(),
            ),
            ConfirmAction::Take(_) => ("LOAD TAKE", "Load the selected take?".into()),
            ConfirmAction::DeleteRack(id) => (
                "DELETE RACK",
                document.rack_delete_summary(*id).unwrap_or_else(|_| "Rack missing".into()),
            ),
            ConfirmAction::DeleteEffect(id) => (
                "DELETE EFFECT",
                document.effect_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete effect?".into()),
            ),
            ConfirmAction::DeleteNode(id) => (
                "DELETE NODE",
                document.node_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete node?".into()),
            ),
            ConfirmAction::DeleteLane(id) => (
                "DELETE LANE",
                document.lane_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete lane?".into()),
            ),
            ConfirmAction::DeleteSection(id) => (
                "DELETE SECTION",
                document.section_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete section?".into()),
            ),
            ConfirmAction::MidiMappings(plan) => plan.prompt(),
        }
    }
}
