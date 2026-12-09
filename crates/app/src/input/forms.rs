//! Keys inside authoring forms.
use super::*;

impl App {
    pub(crate) fn begin_authoring(&mut self, draft: Draft) -> Result<Outcome> {
        let origin = Some(self.navigation());
        self.clear_browser();
        self.input.workspace_mode = crate::state::WorkspaceMode::Normal;
        self.open_sheet_overlay(crate::state::ActiveOverlay::Authoring {
            draft: Box::new(draft),
            origin,
        });
        Ok(self.release_held())
    }

    pub(crate) fn handle_authoring(&mut self, key: KeyEvent) -> Result<Outcome> {
        let (mut draft, origin) = self
            .overlays
            .take_authoring()
            .context("Authoring draft missing")?;
        let prev_field = draft.active_field();
        let out = draft.handle_key(self.doc.project(), key);
        if draft.active_field() != prev_field {
            self.help_ui.draft_scroll_offset = None;
        }
        match out {
            DraftOutcome::Continue => {
                self.overlays
                    .open_sheet(crate::state::ActiveOverlay::Authoring { draft, origin });
                Ok(Outcome::default())
            }
            DraftOutcome::Cancel => {
                if let Some(origin) = origin {
                    self.restore_navigation(origin);
                }
                self.status = "Authoring cancelled · musical state unchanged".into();
                Ok(Outcome::default())
            }
            DraftOutcome::Submit(submission) => {
                let target = submission.target;
                match self.commit_authoring(submission) {
                    Ok(outcome) => {
                        if let Some(id) = target {
                            if !(self.graph_focused()
                                && self.view_state.graph_mode == GraphMode::Composition)
                            {
                                self.select_node(id)?;
                            }
                        }
                        Ok(outcome)
                    }
                    Err(error) => {
                        draft.set_error(format!("{error:#}"));
                        self.overlays
                            .open_sheet(crate::state::ActiveOverlay::Authoring { draft, origin });
                        Ok(Outcome::default())
                    }
                }
            }
        }
    }
}
