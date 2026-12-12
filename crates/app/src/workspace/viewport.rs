//! Cursor-follow policy for workspace views. Explicit navigation re-engages only
//! the viewport it moves; scrolling other views leaves their panned windows intact.
use super::{Selection, Workspace};
use crate::pointer::HoveredContext;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ViewportAnchors {
    selection: Selection,
    score_tile: Option<crate::layout::TileId>,
    arrange_step: u32,
    material_tile: Option<crate::layout::TileId>,
    pattern_cursor: usize,
    mixer_slot: crate::MixerSlot,
}

impl Workspace {
    pub(crate) fn viewport_anchors(&self) -> ViewportAnchors {
        ViewportAnchors {
            selection: self.selection(),
            score_tile: self.active_score_tile(),
            arrange_step: self.arrange().step,
            material_tile: self
                .layout
                .active_tile_id_for_kind(crate::layout::DeckKind::Pattern),
            pattern_cursor: self.pattern_state().position.step(),
            mixer_slot: self.view.mixer_slot,
        }
    }
    pub(crate) fn follow_changed_cursors(&mut self, before: &ViewportAnchors) {
        if self.active_score_tile() == before.score_tile {
            if self.arrange().step != before.arrange_step
                || self.arrange().placement != before.selection.placement()
            {
                self.score_state_mut().viewport_follow_cursor = true;
            }
            if self.arrange().lane != before.selection.lane() {
                self.score_state_mut().lane_follow_cursor = true;
            }
        }
        if self
            .layout
            .active_tile_id_for_kind(crate::layout::DeckKind::Pattern)
            == before.material_tile
            && (self.pattern_state().position.step() != before.pattern_cursor
                || self.subject.node() != before.selection.node())
        {
            self.pattern_state_mut().pattern_free_pan = false;
        }
        if self.subject.rack() != before.selection.rack() {
            self.view.mixer_bank_follow_selection = true;
            self.view.mixer_detail_follow_selection = true;
            self.view.mixer_hovered_chip_scroll = None;
        }
        if self.view.mixer_slot != before.mixer_slot {
            self.view.mixer_detail_follow_selection = true;
        }
    }

    pub(crate) fn update_mixer_viewport(&mut self, width: f32, height: f32, racks: usize) {
        self.view.mixer_page_size =
            crate::view::mixer_bank_capacity_for_width(width, racks, true).max(1);
        self.view.mixer_detail_rows =
            crate::view::mixer_detail_visible_rows_for_height(height).max(1);
        self.score_state_mut().page_steps = None;
    }

    pub(crate) fn set_hover(&mut self, hovered: Option<HoveredContext>) {
        if hovered.is_some() {
            self.view.hover_suppressed_until_move = false;
        }
        self.view.hovered = hovered;
    }

    pub(crate) fn allow_hover(&mut self) {
        self.view.hover_suppressed_until_move = false;
    }

    pub(crate) fn suppress_cross_deck_hover(&mut self) {
        let focused_tile = self.layout.focus();
        let focused_kind = self.layout.focused().map(|deck| deck.kind);
        self.view.hovered = self.view.hovered.filter(|hover| {
            hover.tile == Some(focused_tile) || (hover.tile.is_none() && hover.deck == focused_kind)
        });
        self.view.hover_suppressed_until_move = true;
    }
}
