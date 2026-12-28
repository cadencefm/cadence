//! Selection and scroll rules for the project macro controls.
use super::{zoom::ListZoomChange, ListZoom, Workspace};
use crate::{
    layout::{DeckKind, TileId},
    App, Project,
};
use cadence_core::macros::MAX_PROJECT_MACROS;

/// Selection and the two independently pannable Macro lists.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MacroUiState {
    zoom: ListZoom,
    visible_slots: Option<usize>,
    visible_bindings: Option<usize>,
    slot: u8,
    binding: Option<usize>,
    strip_scroll: Option<usize>,
    binding_scroll: Option<usize>,
}

impl MacroUiState {
    pub fn zoom(&self) -> ListZoom {
        self.zoom
    }

    pub(super) fn reset_for_document(&self) -> Self {
        Self {
            visible_slots: self.visible_slots,
            visible_bindings: self.visible_bindings,
            ..Default::default()
        }
    }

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

    fn focus(&mut self, project: &Project, slot: usize, binding: Option<usize>) {
        let slot = slot.min(MAX_PROJECT_MACROS - 1) as u8;
        if self.slot != slot {
            self.strip_scroll = None;
            self.binding_scroll = None;
            self.slot = slot;
        }
        let binding = binding.and_then(|row| {
            self.binding_count(project)
                .checked_sub(1)
                .map(|last| row.min(last))
        });
        if self.binding != binding {
            self.binding_scroll = None;
            self.binding = binding;
        }
    }

    fn scroll_strip(&mut self, first: usize) {
        self.strip_scroll =
            Some(first.min(MAX_PROJECT_MACROS.saturating_sub(self.visible_slots.unwrap_or(1))));
    }
}

impl App {
    pub fn macro_viewport_context(&self, tile: TileId) -> Option<(ListZoom, usize)> {
        let macros = &self
            .workspace()
            .lens_at(DeckKind::Macros, Some(tile))?
            .state
            .macros;
        Some((macros.zoom(), macros.binding_count(self.project())))
    }

    pub fn set_macros_viewport(
        &mut self,
        tile: TileId,
        visible_slots: usize,
        visible_bindings: usize,
    ) {
        if let Some(macros) = self.workspace_mut().macros_at_mut(Some(tile)) {
            macros.visible_slots = Some(visible_slots.max(1));
            macros.visible_bindings = Some(visible_bindings.max(1));
        }
    }
}

impl Workspace {
    pub(super) fn macros(&self) -> &MacroUiState {
        self.lens_at(DeckKind::Macros, None)
            .map_or(&self.fallback_macros, |deck| &deck.state.macros)
    }

    fn macros_mut(&mut self) -> &mut MacroUiState {
        self.lens_id(DeckKind::Macros, None)
            .and_then(|id| self.layout.deck_mut(id))
            .map_or(&mut self.fallback_macros, |deck| &mut deck.state.macros)
    }

    fn macros_at_mut(&mut self, tile: Option<TileId>) -> Option<&mut MacroUiState> {
        match tile {
            Some(id) => self
                .layout
                .deck_mut(id)
                .filter(|d| d.kind == DeckKind::Macros)
                .map(|d| &mut d.state.macros),
            None => Some(self.macros_mut()),
        }
    }

    pub(super) fn zoom_macros(
        &mut self,
        tile: Option<TileId>,
        change: ListZoomChange,
    ) -> Option<f32> {
        Some(self.macros_at_mut(tile)?.zoom.apply(change))
    }

    pub(crate) fn focus_macro(&mut self, project: &Project, slot: usize, binding: Option<usize>) {
        self.macros_mut().focus(project, slot, binding);
    }

    pub(crate) fn repair_macro_focus(&mut self, project: &Project) {
        let repair = |m: &mut MacroUiState| m.focus(project, usize::from(m.slot), m.binding);
        repair(&mut self.fallback_macros);
        self.layout.for_each_macro_mut(repair);
    }

    pub(crate) fn step_macro(&mut self, project: &Project, delta: isize) {
        let next = usize::from(self.macros().slot).saturating_add_signed(delta);
        self.focus_macro(project, next, None);
    }

    pub(crate) fn scroll_macro_strip(&mut self, first: usize) {
        self.macros_mut().scroll_strip(first);
    }

    pub(crate) fn pan_macros(&mut self, project: &Project, dx: isize, dy: isize) {
        let hovered = self.hovered_context();
        let strip = matches!(
            hovered.as_ref().and_then(|h| h.entity.as_ref()),
            Some(crate::pointer::HoveredEntity::MacroSlot { binding: None, .. })
        );
        let Some(m) = self.macros_at_mut(hovered.and_then(|h| h.tile)) else {
            return;
        };
        if dx != 0 || strip {
            let first = crate::view::macro_window_start(
                MAX_PROJECT_MACROS,
                Some(usize::from(m.slot)),
                m.strip_scroll,
                m.visible_slots.unwrap_or(1),
            );
            m.scroll_strip(first.saturating_add_signed(if dx != 0 { dx } else { dy }));
        }
        if dy != 0 && (!strip || dx != 0) {
            let count = m.binding_count(project);
            let visible = m.visible_bindings.unwrap_or(1);
            let first =
                crate::view::macro_window_start(count, m.binding, m.binding_scroll, visible);
            m.binding_scroll = (count != 0).then(|| {
                first
                    .saturating_add_signed(dy)
                    .min(count.saturating_sub(visible))
            });
        }
    }
}
