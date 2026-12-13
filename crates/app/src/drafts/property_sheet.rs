//! Typed fields, focus and navigation for a single cancellable authoring sheet.
use super::pattern_choices::{Creation, CREATE_CHOICES};
use super::{Draft, DraftField, DraftInput, DraftView, WorkflowDraft};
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
        }
    }

    pub(crate) fn create(origin: Option<Navigation>) -> Self {
        Self::new(Fields::Create(0), origin)
    }

    pub(crate) fn material(draft: Draft, origin: Option<Navigation>) -> Self {
        Self::new(Fields::Material(Box::new(draft)), origin)
    }

    pub(crate) fn for_workflow(draft: WorkflowDraft, origin: Option<Navigation>) -> Self {
        Self::new(Fields::Workflow(Box::new(draft)), origin)
    }

    pub(crate) fn is_chooser(&self) -> bool {
        matches!(self.fields, Fields::Create(_))
    }

    /// `(is_list, searchable, searching)` for the currently focused field.
    pub(crate) fn hint_state(&self) -> (bool, bool, bool) {
        let (field, searching) = match &self.fields {
            Fields::Material(draft) => (draft.field, draft.input.searching),
            Fields::Workflow(draft) => (draft.field, draft.input.searching),
            Fields::Create(_) => return (true, false, false),
        };
        let is_list = matches!(
            field.input_kind(),
            DraftInput::Reference | DraftInput::Choice
        );
        (is_list, field.searchable(), searching)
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

    fn create_view(cursor: usize) -> DraftView {
        DraftView {
            title: "NEW · choose an object".into(),
            fields: Vec::new(),
            field: DraftField::Kind,
            field_label: "Create".into(),
            input: DraftInput::Choice,
            text: String::new(),
            replace_on_type: false,
            query: String::new(),
            searching: false,
            candidates: CREATE_CHOICES
                .iter()
                .map(|choice| choice.candidate())
                .collect(),
            selected: Some(cursor),
            scroll_offset: None,
            summary: "Choose a type; the pending form is cancellable and commits once.".into(),
            preview: Vec::new(),
            error: None,
            can_commit: false,
            hints: Vec::new(),
        }
    }

    pub(crate) fn view(&self, project: &Project) -> DraftView {
        let mut view = match &self.fields {
            Fields::Create(cursor) => Self::create_view(*cursor),
            Fields::Material(draft) => draft.view(project),
            Fields::Workflow(draft) => draft.view(project),
        };
        view.scroll_offset = self.scroll_offset;
        view
    }

    pub(crate) fn focus_search(&mut self) {
        match &mut self.fields {
            Fields::Material(draft) => draft.input.focus_search(draft.field),
            Fields::Workflow(draft) => draft.input.focus_search(draft.field),
            Fields::Create(_) => {}
        }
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

    pub(crate) fn set_error(&mut self, error: String) {
        match &mut self.fields {
            Fields::Material(draft) => draft.set_error(error),
            Fields::Workflow(draft) => draft.set_error(error),
            Fields::Create(_) => {}
        }
    }

    pub(crate) fn activate(&mut self, project: &Project, commit: bool) -> SheetAction {
        self.scroll_offset = None;
        match &mut self.fields {
            Fields::Create(cursor) => SheetAction::Create(CREATE_CHOICES[*cursor].value),
            Fields::Workflow(draft) => SheetAction::Workflow(if commit {
                draft.commit_defaults(project)
            } else {
                draft.advance(project)
            }),
            Fields::Material(draft) => SheetAction::from(if commit {
                draft.commit_defaults(project)
            } else {
                draft.advance(project)
            }),
        }
    }

    pub(crate) fn handle_key(&mut self, project: &Project, key: KeyEvent) -> SheetAction {
        self.scroll_offset = None;
        match &mut self.fields {
            Fields::Create(cursor) => {
                if key.kind != KeyEventKind::Press
                    || key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                {
                    return SheetAction::Continue;
                }
                match key.code {
                    crate::commands::dialog::NEXT => {
                        *cursor = (*cursor + 1).min(CREATE_CHOICES.len() - 1)
                    }
                    crate::commands::dialog::PREVIOUS => *cursor = cursor.saturating_sub(1),
                    crate::commands::dialog::ACCEPT => {
                        return SheetAction::Create(CREATE_CHOICES[*cursor].value)
                    }
                    crate::commands::dialog::CANCEL => return SheetAction::Cancel,
                    KeyCode::Char(c) => {
                        if let Some(choice) = CREATE_CHOICES
                            .iter()
                            .find(|item| item.key.eq_ignore_ascii_case(&c))
                        {
                            return SheetAction::Create(choice.value);
                        }
                    }
                    _ => {}
                }
                SheetAction::Continue
            }
            Fields::Workflow(draft) => SheetAction::Workflow(draft.handle_key(project, key)),
            Fields::Material(draft) => SheetAction::from(draft.handle_key(project, key)),
        }
    }
}

impl From<DraftOutcome> for SheetAction {
    fn from(outcome: DraftOutcome) -> Self {
        match outcome {
            DraftOutcome::Continue => Self::Continue,
            DraftOutcome::Cancel => Self::Cancel,
            DraftOutcome::Submit(submission) => Self::Submit(submission),
        }
    }
}

/// The sheet owns its fields. Only the requested session operation leaves it.
pub(crate) enum SheetAction {
    Continue,
    Cancel,
    Create(Creation),
    Submit(super::DraftSubmission),
    Workflow(super::WorkflowOutcome),
}
