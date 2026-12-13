//! The active confirmation owns its available responses. The keyboard and
//! pointer select a response without reproducing its save or discard policy.
use crate::commands::ConfirmVerb;
use crate::controller::dispatch::playback::assets::publication::PendingAsset;
use crate::controller::dispatch::{AssetSave, Request};
use crate::groove_browser::GrooveExport;
use crate::{find_import_format_for_path, Action, App, Document, Id, Outcome, TakeSession};
use anyhow::Result;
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
    ReplaceProject(PathBuf, crate::PersistenceStamp),
    ReplaceGrooveBank(Arc<GrooveExport>),
    ReplaceAsset(Arc<PendingAsset>),
    New(Option<String>),
    Open(PathBuf),
    ImportExternal(PathBuf),
    Take(Arc<crate::live_session::PendingTake>),
    RecoverRecording(crate::RecordingWrite),
    DeleteRack(Id),
    DeleteEffect(Id),
    DeleteNode(Id),
    DeleteLane(Id),
    DeleteSection(Id),
    ClearMidiMappings,
    SwitchMidiProfile(String),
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

    pub(crate) fn save_label(self) -> Option<&'static str> {
        self.label(ConfirmVerb::SaveAndContinue)
    }
}

impl ConfirmAction {
    fn choices(&self, doc: &Document, takes: &TakeSession) -> Choices {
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
            Self::ImportExternal(_) => project("Import", "Discard & Import", "Save & Import"),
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
            Self::ClearMidiMappings => single("Clear All"),
            Self::SwitchMidiProfile(_) => single("Switch"),
        }
    }
}

impl App {
    pub(crate) fn confirm_choices(&self) -> Option<Choices> {
        Some(
            self.overlays()
                .confirm()?
                .choices(self.document(), self.takes()),
        )
    }

    pub(crate) fn respond_confirm(&mut self, verb: ConfirmVerb) -> Result<Outcome> {
        let Some(choice) = self
            .confirm_choices()
            .and_then(|choices| choices.resolve(verb))
        else {
            return Ok(Outcome::default());
        };
        let Some(action) = self.take_confirmation() else {
            return Ok(Outcome::default());
        };
        match choice {
            Response::SaveProject(_) | Response::SaveProjectAs => {
                self.request_save(Some(AfterProjectSave(action)))
            }
            Response::SaveTake => {
                let ConfirmAction::Take(pending) = action else {
                    anyhow::bail!("Take confirmation expired");
                };
                self.apply(Request::ConfirmTake(
                    ApprovedReplacement(pending),
                    TakeDisposition::Save,
                ))
            }
            Response::RetryRecording => {
                let ConfirmAction::RecoverRecording(ticket) = action else {
                    anyhow::bail!("Recording confirmation expired");
                };
                self.retry_recording(&ticket)
            }
            Response::Proceed(_) => self.execute_confirmed_action(action),
            Response::Cancel => {
                self.set_status("Cancelled");
                Ok(self.release_held())
            }
        }
    }

    pub(crate) fn resume_after_project_save(
        &mut self,
        approved: AfterProjectSave,
    ) -> Result<Outcome> {
        self.execute_confirmed_action(approved.0)
    }

    fn execute_confirmed_action(&mut self, action: ConfirmAction) -> Result<Outcome> {
        match action {
            ConfirmAction::ReplaceGrooveBank(plan) => {
                self.replace_groove_bank(ApprovedReplacement(plan))
            }
            ConfirmAction::ReplaceAsset(plan) => self.apply(Request::SaveAsset(
                AssetSave::Replace(ApprovedReplacement(plan)),
            )),
            ConfirmAction::RecoverRecording(ticket) => {
                self.discard_recording(ApprovedReplacement(Arc::new(ticket)))
            }
            ConfirmAction::ReplaceProject(path, expected) => {
                anyhow::ensure!(
                    self.durable_document().stamp() == expected,
                    "Project changed. Review the save destination again."
                );
                self.save_confirmed_project(ApprovedReplacement(Arc::new(path)))
            }
            ConfirmAction::Quit => {
                self.finish_take_for_exit()?;
                Ok(Outcome {
                    quit: true,
                    discard_recovery: true,
                    ..Outcome::default()
                })
            }
            ConfirmAction::New(title) => self.apply(Action::New { title }),
            ConfirmAction::Open(path) => self.apply(Action::Load { path }),
            ConfirmAction::ImportExternal(path) => self.apply(Action::ImportExternal { path }),
            ConfirmAction::Take(pending) => self.apply(Request::ConfirmTake(
                ApprovedReplacement(pending),
                TakeDisposition::Discard,
            )),
            ConfirmAction::DeleteRack(rack) => self.apply(Action::DeleteRack { rack }),
            ConfirmAction::DeleteEffect(device) => self.apply(Action::DeleteEffect { device }),
            ConfirmAction::DeleteNode(node) => self.apply(Action::DeleteNode { node }),
            ConfirmAction::DeleteLane(lane) => self.apply(Action::DeleteLane { lane }),
            ConfirmAction::DeleteSection(section) => self.apply(Action::DeleteSection { section }),
            ConfirmAction::ClearMidiMappings => Ok(self.clear_user_midi_mappings()),
            ConfirmAction::SwitchMidiProfile(target_id) => {
                Ok(self.apply_builtin_midi_profile(&target_id, true))
            }
        }
    }
    pub fn confirm_prompt(&self) -> Option<(&'static str, String)> {
        let action = self.overlays().confirm()?;
        let choices = self.confirm_choices()?;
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
        Some(match action {
            ConfirmAction::RecoverRecording(_) => (
                "UNSAVED AUDIO RECORDING",
                "Audio is held in memory. Retry saves to an unused name.\nCancel keeps the recording. Discard permanently clears it.".into(),
            ),
            ConfirmAction::Quit => project("quitting", ("QUIT CADENCE", "Quit Cadence now?".into())),
            ConfirmAction::ReplaceGrooveBank(plan) => ("REPLACE GROOVE BANK FILE", plan.prompt()),
            ConfirmAction::ReplaceAsset(plan) => plan.prompt(),
            ConfirmAction::ReplaceProject(path, _) => (
                "REPLACE PROJECT FILE",
                format!("Replace the existing file?\n{}", path.display()),
            ),
            ConfirmAction::New(_) => project(
                "starting a new project", ("NEW PROJECT", "Start a fresh blank project?".into()),
            ),
            ConfirmAction::Open(_) => project(
                "opening another project", ("OPEN PROJECT", "Open the selected project?".into()),
            ),
            ConfirmAction::ImportExternal(path) => {
                let label = find_import_format_for_path(self.host_io(), path)
                    .map_or("external song", |spec| spec.label);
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
                self.rack_delete_summary(*id).unwrap_or_else(|_| "Rack missing".into()),
            ),
            ConfirmAction::DeleteEffect(id) => (
                "DELETE EFFECT",
                self.effect_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete effect?".into()),
            ),
            ConfirmAction::DeleteNode(id) => (
                "DELETE NODE",
                self.node_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete node?".into()),
            ),
            ConfirmAction::DeleteLane(id) => (
                "DELETE LANE",
                self.lane_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete lane?".into()),
            ),
            ConfirmAction::DeleteSection(id) => (
                "DELETE SECTION",
                self.section_delete_summary(*id)
                    .unwrap_or_else(|_| "Delete section?".into()),
            ),
            ConfirmAction::ClearMidiMappings => {
                let count = self.config().midi_mappings.len();
                (
                    "CLEAR USER MIDI MAPPINGS",
                    format!(
                        "Clear {count} user MIDI mapping{}? Built-in profile bindings remain.",
                        if count == 1 { "" } else { "s" }
                    ),
                )
            }
            ConfirmAction::SwitchMidiProfile(target_id) => {
                let target_name = cadence_core::midi_map::MidiProfile::by_id(target_id).name;
                let detail = match (
                    self.midi().custom_profile(),
                    self.config().midi_mappings.len(),
                ) {
                    (Some(custom), 0) => format!(
                        "Switch profile to {target_name}? Unloads custom profile '{}'.",
                        custom.name
                    ),
                    (Some(custom), n) => format!(
                        "Switch profile to {target_name}? Unloads custom profile '{}' and clears {n} user mapping{}.",
                        custom.name,
                        if n == 1 { "" } else { "s" }
                    ),
                    (None, n) => format!(
                        "Switch profile to {target_name}? Clears {n} user mapping{}.",
                        if n == 1 { "" } else { "s" }
                    ),
                };
                ("SWITCH MIDI PROFILE", detail)
            }
        })
    }
}
