//! Selection and scroll rules for the project macro controls.
use super::Workspace;
use crate::Project;
use cadence_core::macros::MAX_PROJECT_MACROS;

/// Selection and the two independently pannable Macro lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MacroUiState {
    slot: u8,
    binding: Option<usize>,
    strip_scroll: Option<usize>,
    binding_scroll: Option<usize>,
}

impl MacroUiState {
    pub fn slot(&self) -> u8 {
        self.slot
    }
    pub fn binding(&self) -> Option<usize> {
        self.binding
    }
    pub fn strip_scroll(&self) -> Option<usize> {
        self.strip_scroll
    }
    pub fn binding_scroll(&self) -> Option<usize> {
        self.binding_scroll
    }

    fn binding_count(&self, project: &Project) -> usize {
        project
            .macro_control(self.slot)
            .map_or(0, |m| m.bindings.len())
    }
}

impl Workspace {
    pub(crate) fn focus_macro(&mut self, project: &Project, slot: usize, binding: Option<usize>) {
        let slot = slot.min(MAX_PROJECT_MACROS - 1) as u8;
        let focus = &mut self.macros;
        if focus.slot != slot {
            focus.strip_scroll = None;
            focus.binding_scroll = None;
            focus.slot = slot;
        }
        let binding = binding.and_then(|row| {
            focus
                .binding_count(project)
                .checked_sub(1)
                .map(|last| row.min(last))
        });
        if focus.binding != binding {
            focus.binding_scroll = None;
            focus.binding = binding;
        }
    }

    pub(crate) fn repair_macro_focus(&mut self, project: &Project) {
        self.focus_macro(project, usize::from(self.macros.slot), self.macros.binding);
    }

    pub(crate) fn step_macro(&mut self, project: &Project, delta: isize) {
        let next = usize::from(self.macros.slot).saturating_add_signed(delta);
        self.focus_macro(project, next, None);
    }

    pub(crate) fn scroll_macro_strip(&mut self, first: usize) {
        self.macros.strip_scroll = Some(first.min(MAX_PROJECT_MACROS - 1));
    }

    pub(crate) fn pan_macros(&mut self, project: &Project, dx: isize, dy: isize) {
        let strip = matches!(
            self.view.hovered.as_ref().and_then(|h| h.entity),
            Some(crate::pointer::HoveredEntity::MacroSlot { binding: None, .. })
        );
        if dx != 0 || strip {
            let first = self
                .macros
                .strip_scroll
                .unwrap_or(usize::from(self.macros.slot));
            self.scroll_macro_strip(first.saturating_add_signed(if dx != 0 { dx } else { dy }));
        }
        if dy != 0 && (!strip || dx != 0) {
            let first = self
                .macros
                .binding_scroll
                .or(self.macros.binding)
                .unwrap_or(0);
            self.macros.binding_scroll = self
                .macros
                .binding_count(project)
                .checked_sub(1)
                .map(|last| first.saturating_add_signed(dy).min(last));
        }
    }
}
