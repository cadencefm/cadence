//! Cursor-follow policy for workspace views. Explicit navigation re-engages only
//! the viewport it moves; scrolling other views leaves their panned windows intact.
use super::{Selection, Workspace};
use crate::layout::{DeckKind, TileId};
use crate::pointer::{HoveredContext, HoveredEntity};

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

    pub(crate) fn set_hover(&mut self, hovered: Option<HoveredContext>) -> bool {
        // Rendered Mixer hints follow the target, even on unhighlighted chrome.
        fn mixer_target(ctx: &HoveredContext) -> Option<(Option<TileId>, Option<&HoveredEntity>)> {
            (ctx.deck == Some(DeckKind::Mixer)).then_some((ctx.tile, ctx.entity.as_ref()))
        }
        let changed = self.hover.context.as_ref().and_then(mixer_target)
            != hovered.as_ref().and_then(mixer_target);
        if hovered.is_some() {
            self.hover.suppressed_until_move = false;
        }
        self.hover.context = hovered;
        changed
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
