//! Cursor-follow policy for workspace views. Explicit navigation re-engages only
//! the viewport it moves; scrolling other views leaves their panned windows intact.
use super::{Selection, Workspace};
use crate::layout::{DeckKind, TileId};
use crate::pointer::{HoveredContext, ViewportTarget};

/// Hovered musical context and the latch that blocks incidental cross-tile
/// retargeting until the pointer moves after a keyboard focus change.
#[derive(Clone, Debug, Default)]
pub(super) struct HoverState {
    context: Option<HoveredContext>,
    suppressed_until_move: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ViewportAnchors {
    selection: Selection,
    score_tile: Option<crate::layout::TileId>,
    arrange_step: u32,
    material_tile: Option<crate::layout::TileId>,
    pattern_cursor: usize,
}

impl Workspace {
    /// An explicit pointer address cannot fall through to a visible sibling
    /// after a tile closes, changes kind or is hidden by maximization.
    pub(crate) fn resolve_viewport(
        &self,
        target: ViewportTarget,
    ) -> Option<(DeckKind, Option<TileId>)> {
        let kind = target.deck();
        let tile = target.tile_id();
        if let Some(id) = tile {
            if self.layout.zoomed() && self.layout.focus() != id {
                return None;
            }
            self.lens_at(kind, tile)?;
        }
        Some((kind, tile))
    }

    pub(crate) fn viewport_anchors(&self) -> ViewportAnchors {
        ViewportAnchors {
            selection: self.selection(),
            score_tile: self.active_score_tile(),
            arrange_step: self.arrange().step,
            material_tile: self
                .layout
                .active_tile_id_for_kind(crate::layout::DeckKind::Pattern),
            pattern_cursor: self.pattern_state().position.step(),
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
    }

    pub(crate) fn invalidate_score_page(&mut self) {
        self.score_state_mut().page_steps = None;
    }

    pub(crate) fn hovered_context(&self) -> Option<HoveredContext> {
        self.hover.context.clone()
    }

    pub(crate) fn hover_suppressed(&self) -> bool {
        self.hover.suppressed_until_move
    }

    pub(crate) fn set_hover(&mut self, hovered: Option<HoveredContext>) {
        if hovered.is_some() {
            self.hover.suppressed_until_move = false;
        }
        self.hover.context = hovered;
    }

    pub(crate) fn allow_hover(&mut self) {
        self.hover.suppressed_until_move = false;
    }

    pub(crate) fn suppress_cross_deck_hover(&mut self) {
        // The same tile ID can now display another lens, occurrence or rack.
        self.hover.context = None;
        self.hover.suppressed_until_move = true;
    }
}
