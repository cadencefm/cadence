//! Cursor-follow policy for workspace views. Explicit navigation re-engages only
//! the viewport it moves; scrolling other views leaves their panned windows intact.
use super::{Selection, Workspace};
use crate::pointer::HoveredContext;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ViewportAnchors {
    selection: Selection,
    arrange_step: u32,
    pattern_cursor: usize,
    sample_tile: Option<crate::layout::TileId>,
    sample_cursor_frame: usize,
    mixer_slot: crate::MixerSlot,
    bank_launch_idx: usize,
    rack_tile: Option<crate::layout::TileId>,
    patchbay_col: usize,
    patchbay_row: usize,
    panel_slot: usize,
    macro_cursor: usize,
    macro_binding: Option<usize>,
}

impl Workspace {
    pub(crate) fn viewport_anchors(&self) -> ViewportAnchors {
        let rack_ui = self.rack_ui();
        ViewportAnchors {
            selection: self.selection,
            arrange_step: self.arrange.step,
            pattern_cursor: self.pattern_state().position.step(),
            sample_tile: self
                .layout
                .active_tile_id_for_kind(crate::layout::DeckKind::Sample),
            sample_cursor_frame: self.sample().cursor_frame,
            mixer_slot: self.view.mixer_slot,
            bank_launch_idx: self.view.bank_launch_idx,
            rack_tile: self
                .layout
                .active_tile_id_for_kind(crate::layout::DeckKind::Rack),
            patchbay_col: rack_ui.patchbay_col,
            patchbay_row: rack_ui.patchbay_row,
            panel_slot: rack_ui.panel_slot,
            macro_cursor: self.view.macro_cursor,
            macro_binding: self.view.macro_binding_cursor,
        }
    }
    pub(crate) fn follow_changed_cursors(
        &mut self,
        before: &ViewportAnchors,
        voice_rack_active: bool,
    ) {
        if self.arrange.step != before.arrange_step
            || self.selection.placement() != before.selection.placement()
        {
            self.score_state_mut().viewport_follow_cursor = true;
        }
        if self.selection.lane() != before.selection.lane() {
            self.score_state_mut().lane_follow_cursor = true;
        }
        if self.pattern_state().position.step() != before.pattern_cursor
            || self.selection.node() != before.selection.node()
        {
            self.pattern_state_mut().pattern_free_pan = false;
        }
        if self
            .layout
            .active_tile_id_for_kind(crate::layout::DeckKind::Sample)
            == before.sample_tile
            && self.sample().cursor_frame != before.sample_cursor_frame
        {
            self.sample_mut().view_follow_cursor = true;
        }
        if self.selection.rack() != before.selection.rack() {
            self.view.mixer_bank_follow_selection = true;
            self.view.mixer_detail_follow_selection = true;
            self.view.mixer_hovered_chip_scroll = None;
        }
        if self.view.mixer_slot != before.mixer_slot {
            self.view.mixer_detail_follow_selection = true;
        }
        if self.view.bank_launch_idx != before.bank_launch_idx {
            self.view.bank_part_follow_selection = true;
        }
        if voice_rack_active
            && self
                .layout
                .active_tile_id_for_kind(crate::layout::DeckKind::Rack)
                == before.rack_tile
        {
            let ui = self.rack_ui_mut();
            if ui.patchbay_col != before.patchbay_col {
                ui.patchbay_col_scroll = None;
            }
            if ui.patchbay_row != before.patchbay_row {
                ui.patchbay_row_scroll = None;
            }
            if ui.panel_slot != before.panel_slot {
                ui.strip_scroll = 0;
            }
        }
        if self.view.macro_cursor != before.macro_cursor {
            self.view.macro_strip_scroll = None;
            self.view.macro_binding_scroll = None;
        }
        if self.view.macro_binding_cursor != before.macro_binding {
            self.view.macro_binding_scroll = None;
        }
    }

    pub(crate) fn update_mixer_viewport(&mut self, width: f32, height: f32, racks: usize) {
        self.view.mixer_page_size =
            crate::view::mixer_bank_capacity_for_width(width, racks, true).max(1);
        self.view.mixer_detail_rows =
            crate::view::mixer_detail_visible_rows_for_height(height).max(1);
        self.score_state_mut().page_steps = None;
    }

    pub(crate) fn update_bank_viewport(&mut self, lane_rows: usize, material_rows: usize) {
        self.view.bank_lane_rows = Some(lane_rows.max(1));
        self.view.bank_material_rows = Some(material_rows.max(1));
    }

    pub(crate) fn set_hover(&mut self, hovered: Option<HoveredContext>) {
        if hovered.is_some() {
            self.view.hover_suppressed_until_move = false;
        }
        self.view.hovered = hovered;
    }

    pub(crate) fn suppress_cross_deck_hover(&mut self) {
        let focused_tile = self.layout.focus();
        let focused_kind = self.layout.focused().map(|deck| deck.kind);
        self.view.hovered = self.view.hovered.filter(|hover| {
            hover.tile == Some(focused_tile) || (hover.tile.is_none() && hover.deck == focused_kind)
        });
        self.view.hover_suppressed_until_move = true;
    }

    pub(crate) fn open_sample(&mut self, target: (u64, u16, u16), frames: usize, start: usize) {
        let sample = self.sample_mut();
        if sample.last_target != Some(target) {
            sample.last_target = Some(target);
            sample.cursor_frame = start.min(frames.saturating_sub(1));
            sample.zoom = 1.0;
            sample.view_start_frame = 0;
            sample.view_follow_cursor = true;
        }
    }
}
