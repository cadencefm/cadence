//! Typed fields, focus and navigation for a single cancellable authoring sheet.
use super::form::is_picker;
use super::{Draft, DraftView, WorkflowDraft, CREATE_CHOICES};
use crate::layout::TileId;
use crate::*;

enum Fields {
    Create(usize),
    Material(Box<Draft>),
    Workflow(Box<WorkflowDraft>),
}

pub(crate) struct PropertySheet {
    fields: Fields,
    pub(crate) origin: Option<Navigation>,
    pub(crate) scroll_offset: Option<usize>,
    /// The lens a phrase form was opened in, whose Edit scope its changes follow.
    from: Option<TileId>,
}

impl PropertySheet {
    /// Settings and Song Properties share keyboard traversal and group wrapping.
    pub(crate) fn move_cursor(
        cursor: &mut usize,
        groups: &[&str],
        movement: crate::commands::PropertyMove,
    ) {
        use crate::commands::PropertyMove::*;
        const PAGE: usize = 6;
        let last = groups.len().saturating_sub(1);
        let current = (*cursor).min(last);
        *cursor = match movement {
            NextRow => current.saturating_add(1).min(last),
            PrevRow => current.saturating_sub(1),
            FirstRow => 0,
            LastRow => last,
            PageUp => current.saturating_sub(PAGE),
            PageDown => current.saturating_add(PAGE).min(last),
            NextGroup | PrevGroup => {
                crate::jump_group_index(groups, current, movement == NextGroup).unwrap_or(current)
            }
        };
    }

    fn new(fields: Fields, origin: Option<Navigation>) -> Self {
        Self {
            fields,
            origin,
            scroll_offset: None,
            from: None,
        }
    }

    pub(super) fn create(origin: Option<Navigation>) -> Self {
        Self::new(Fields::Create(0), origin)
    }

    pub(crate) fn material(draft: Draft, origin: Option<Navigation>, from: TileId) -> Self {
        Self {
            from: Some(from),
            ..Self::new(Fields::Material(Box::new(draft)), origin)
        }
    }

    pub(super) fn for_workflow(draft: WorkflowDraft, origin: Option<Navigation>) -> Self {
        Self::new(Fields::Workflow(Box::new(draft)), origin)
    }

    pub(crate) fn is_chooser(&self) -> bool {
        matches!(self.fields, Fields::Create(_))
    }

    pub(crate) fn mode_name(&self) -> &'static str {
        match self.fields {
            Fields::Create(_) => "NEW",
            Fields::Material(_) => "AUTHORING",
            Fields::Workflow(_) => "WORKFLOW",
        }
    }

    pub(crate) fn workflow(&self) -> Option<&WorkflowDraft> {
        if let Fields::Workflow(draft) = &self.fields {
            Some(draft)
        } else {
            None
        }
    }

    pub(crate) fn workflow_mut(&mut self) -> Option<&mut WorkflowDraft> {
        if let Fields::Workflow(draft) = &mut self.fields {
            Some(draft)
        } else {
            None
        }
    }

    pub(crate) fn view(&self, project: &Project) -> DraftView {
        let mut view = match &self.fields {
            Fields::Create(cursor) => App::create_view(*cursor),
            Fields::Material(draft) => draft.view(project),
            Fields::Workflow(draft) => draft.view(project),
        };
        view.scroll_offset = self.scroll_offset;
        view
    }

    pub(crate) fn focus_search(&mut self) {
        let input = match &mut self.fields {
            Fields::Material(draft) if draft.field.is_reference() => &mut draft.input,
            Fields::Workflow(draft) if is_picker(draft.field) => &mut draft.input,
            _ => return,
        };
        input.searching = true;
        input.error = None;
    }

    pub(crate) fn select_field(&mut self, project: &Project, index: usize) {
        let fields = match &self.fields {
            Fields::Create(_) => return,
            Fields::Material(draft) => draft.fields(),
            Fields::Workflow(draft) => draft.fields(),
        };
        let Some(&field) = fields.get(index) else {
            return;
        };
        match &mut self.fields {
            Fields::Create(_) => return,
            Fields::Material(draft) => {
                if draft.field != field {
                    draft.enter(field, project);
                }
                draft.input.error = None;
            }
            Fields::Workflow(draft) => {
                if draft.field != field {
                    draft.enter(project, field);
                }
                draft.input.error = None;
            }
        }
        self.scroll_offset = None;
    }

    pub(crate) fn select_candidate(&mut self, project: &Project, row: usize) -> bool {
        match &mut self.fields {
            Fields::Create(cursor) => {
                if row >= CREATE_CHOICES.len() {
                    return false;
                }
                *cursor = row;
                true
            }
            Fields::Material(draft) => draft.select_candidate_row(project, row),
            Fields::Workflow(draft) => draft.select_candidate_row(project, row),
        }
    }
}

impl App {
    pub(crate) fn begin_authoring(&mut self, draft: Draft) -> Result<Outcome> {
        let origin = Some(self.navigation());
        let from = self.workspace().edit_tile();
        self.clear_browser();
        self.input_mut().enter_studio();
        self.open_sheet_overlay(ActiveOverlay::Properties(PropertySheet::material(
            draft, origin, from,
        )));
        Ok(self.release_held())
    }

    /// Keep the same sheet on the stack through validation and sample selection.
    /// Only acceptance or cancellation consumes its navigation origin.
    pub(crate) fn handle_property_sheet(&mut self, key: KeyEvent) -> Result<Outcome> {
        let owners = self.owners();
        let sheet = owners
            .overlays
            .properties_mut()
            .context("Property sheet missing")?;
        sheet.scroll_offset = None;
        let from = sheet.from;
        match &mut sheet.fields {
            Fields::Create(cursor) => {
                if key.kind != KeyEventKind::Press
                    || key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                {
                    return Ok(Outcome::default());
                }
                let choice = match key.code {
                    crate::commands::dialog::NEXT => {
                        *cursor = (*cursor + 1).min(CREATE_CHOICES.len() - 1);
                        None
                    }
                    crate::commands::dialog::PREVIOUS => {
                        *cursor = cursor.saturating_sub(1);
                        None
                    }
                    crate::commands::dialog::ACCEPT => Some(CREATE_CHOICES[*cursor].0),
                    KeyCode::Char(c) => CREATE_CHOICES
                        .iter()
                        .find(|(k, _, _)| k.eq_ignore_ascii_case(&c))
                        .map(|(k, _, _)| *k),
                    crate::commands::dialog::CANCEL => {
                        self.cancel_workflow_origin();
                        None
                    }
                    _ => None,
                };
                if let Some(choice) = choice {
                    self.choose_creation(choice);
                }
                Ok(Outcome::default())
            }
            Fields::Workflow(draft) => {
                let outcome = draft.handle_key(owners.doc.project(), key);
                self.apply_workflow_outcome(outcome)
            }
            Fields::Material(draft) => match draft.handle_key(owners.doc.project(), key) {
                DraftOutcome::Continue => Ok(Outcome::default()),
                DraftOutcome::Cancel => {
                    self.cancel_workflow_origin();
                    Ok(Outcome::default())
                }
                DraftOutcome::Submit(submission) => {
                    let target = submission.target;
                    match self.edit_from(from, |app| app.commit_authoring(submission)) {
                        Ok(outcome) => {
                            self.overlays_mut().close_properties();
                            if let Some(id) = target {
                                if self.focused_deck_kind() != Some(DeckKind::Pattern)
                                    && !(self.graph_focused()
                                        && self.workspace().graph().mode()
                                            == GraphMode::Composition)
                                {
                                    self.select_node(id)?;
                                }
                            }
                            Ok(outcome)
                        }
                        Err(error) => {
                            let message = format!("{error:#}");
                            if let Some(PropertySheet {
                                fields: Fields::Material(draft),
                                ..
                            }) = self.overlays_mut().properties_mut()
                            {
                                draft.set_error(message.clone());
                            }
                            self.set_status(message);
                            Ok(Outcome::default())
                        }
                    }
                }
            },
        }
    }
}
