//! Route the active authoring sheet's decisions and restore its opening context.
use super::*;
use crate::drafts::{Creation, SheetAction};

impl App {
    pub(crate) fn begin_authoring(&mut self, draft: Draft) -> Result<Outcome> {
        let origin = Some(self.navigation());
        self.clear_browser();
        self.editor.input.enter_studio();
        self.open_sheet_overlay(ActiveOverlay::Properties(PropertySheet::material(
            draft, origin,
        )));
        Ok(self.release_held())
    }

    fn choose_creation(&mut self, choice: Creation) {
        let origin = self.editor.overlays.take_top_origin();
        let material = match choice {
            Creation::Source(kind) => Draft::new_source(kind, self.project()),
            Creation::Derive => Draft::derive(self.selected_node()),
            Creation::Workflow(kind) => {
                let draft = WorkflowDraft::new(
                    kind,
                    self.project(),
                    self.workflow_context(),
                    self.presets(),
                );
                self.open_workflow_draft(draft, origin);
                return;
            }
        };
        self.open_sheet_overlay(ActiveOverlay::Properties(PropertySheet::material(
            material, origin,
        )));
    }

    /// Release the sheet borrow before any action that can close or suspend it.
    pub(crate) fn handle_property_sheet(&mut self, key: KeyEvent) -> Result<Outcome> {
        let action = self
            .editor
            .overlays
            .properties_mut()
            .context("Property sheet missing")?
            .handle_key(self.playback.project(), key);
        match action {
            SheetAction::Continue => {}
            SheetAction::Cancel => self.cancel_workflow_origin(),
            SheetAction::Create(choice) => self.choose_creation(choice),
            SheetAction::Workflow(outcome) => return self.apply_workflow_outcome(outcome),
            SheetAction::Submit(submission) => {
                let target = submission.target;
                let outcome = match self.commit_authoring(submission) {
                    Ok(outcome) => outcome,
                    Err(error) => return Ok(self.authoring_error(error)),
                };
                self.editor.overlays.close_properties();
                if let Some(id) = target {
                    if self.focused_deck_kind() != Some(DeckKind::Pattern)
                        && !(self.graph_focused()
                            && self.lenses().graph().mode() == GraphMode::Composition)
                    {
                        self.apply(StudioCommand::OpenNode(id))?;
                    }
                }
                return Ok(outcome);
            }
        }
        Ok(Outcome::default())
    }

    pub(crate) fn authoring_error(&mut self, error: anyhow::Error) -> Outcome {
        let message = format!("{error:#}");
        if let Some(sheet) = self.editor.overlays.properties_mut() {
            sheet.set_error(message.clone());
        }
        self.set_status(message);
        Outcome::default()
    }

    pub(crate) fn apply_workflow_sample_folder(&mut self, path: PathBuf) -> Result<Outcome> {
        let draft = self
            .editor
            .overlays
            .workflow_mut()
            .context("No active workflow draft awaiting a sample folder")?;
        let display = path.to_string_lossy().into_owned();
        draft.set_sample_folder(display.clone())?;
        self.set_status(format!(
            "Selected sample folder: {display} · ready to import"
        ));
        Ok(Outcome::default())
    }

    /// Direct actions run in the opening context and can navigate to a new subject.
    pub(crate) fn restore_workflow_origin(&mut self) {
        if let Some(origin) = self.editor.overlays.take_top_origin() {
            self.restore_navigation(origin);
        }
    }

    fn close_workflow(&mut self) {
        let origin = self.editor.overlays.take_top_origin();
        self.editor.overlays.close_properties();
        if let Some(origin) = origin {
            self.restore_navigation(origin);
        }
    }

    pub(crate) fn cancel_workflow_origin(&mut self) {
        self.close_workflow();
        self.set_status("Creation cancelled · musical state unchanged");
    }

    pub(crate) fn finish_saved_preset(&mut self, message: &mut String) -> Outcome {
        self.restore_workflow_origin();
        // The preset is already on disk. A later audition error cannot roll it back.
        self.finish_workflow_action(Outcome::default())
            .unwrap_or_else(|error| {
                self.close_workflow();
                message.push_str(&format!(" · could not stop audition: {error:#}"));
                Outcome::default()
            })
    }

    pub(crate) fn finish_workflow_action(&mut self, mut outcome: Outcome) -> Result<Outcome> {
        if self.is_any_auditioning() {
            outcome.merge(self.apply(Action::StopAudition)?);
        }
        outcome.merge(self.apply(AuditionRequest::EndPreview)?);
        self.close_workflow();
        Ok(outcome)
    }
}
