//! Typed [`PointerOp`] execution across workspace chrome, decks, and overlays.
use super::*;

impl App {
    /// Apply one typed [`PointerOp`] through the session's authoritative controller paths.
    pub fn apply_pointer_op(&mut self, op: impl Into<PointerOp>) -> Result<Outcome> {
        let op = op.into();
        let is_scroll = matches!(op, PointerOp::Viewport(ViewportOp::ScrollDeck { .. }));
        let before = (!is_scroll).then(|| self.capture_cursor_follow_snapshot());
        // Typed continuous writes may share an address key even when a
        // caller has not bracketed them with an explicit drag generation.
        if !matches!(op, PointerOp::Drag(_)) && !self.input.drag.is_active() {
            self.doc.break_coalesce();
        }
        let revision = self.revision();
        let res = op.dispatch(self);
        self.input.drag.observe(revision, self.revision());
        if let Some(snap) = before.as_ref() {
            self.sync_follow_after_cursor_change(snap);
        }
        self.sync_viewports();
        if let Err(error) = &res {
            self.set_status(format!("{error:#}"));
        }
        res
    }

    pub(crate) fn dismiss_active_overlay(&mut self) -> Result<Outcome> {
        let Some(top) = self.overlays.top() else {
            return Ok(Outcome::default());
        };
        if !matches!(top, ActiveOverlay::Radial(_)) {
            self.status.clear();
        }
        match top {
            ActiveOverlay::PresetBrowser(_) | ActiveOverlay::GrooveBrowser(_) => {
                self.cancel_active_preview_browser()
            }
            ActiveOverlay::Browser(_) => Ok(self.close_browser()),
            ActiveOverlay::Properties(_) => {
                self.cancel_workflow_origin();
                Ok(self.stop_preview_audition_silent())
            }
            ActiveOverlay::Search { .. } => {
                self.cancel_material_search();
                Ok(Outcome::default())
            }
            ActiveOverlay::ValueInput(_) => {
                self.overlays.take_value_input();
                Ok(Outcome::default())
            }
            ActiveOverlay::Picker(_) => {
                self.overlays.take_picker();
                if self.is_any_auditioning() {
                    self.stop_audition()
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Palette(_) => {
                self.overlays.take_palette();
                Ok(Outcome::default())
            }
            ActiveOverlay::Radial(_) => {
                self.close_radial();
                Ok(Outcome::default())
            }
            ActiveOverlay::FileHub(_) => {
                self.overlays.clear_pending_confirm();
                self.overlays.pop();
                Ok(Outcome::default())
            }
            ActiveOverlay::SongProperties(_) => {
                self.overlays.pop();
                Ok(Outcome::default())
            }
            ActiveOverlay::Card { .. } => {
                self.overlays.help.clear_search();
                self.overlays.pop();
                Ok(Outcome::default())
            }
            ActiveOverlay::Settings => {
                self.overlays.settings.clear_editing();
                self.overlays.pop();
                Ok(Outcome::default())
            }
            ActiveOverlay::Confirm(_) | ActiveOverlay::ArrangementInspect => {
                self.overlays.pop();
                Ok(self.release_held())
            }
        }
    }

    pub(crate) fn select_arrange_placement(
        &mut self,
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    ) {
        let prev_node = self.selected_node();
        self.suspend_follow();
        if self.lane(lane_id).is_some() {
            self.workspace.select_lane(Some(lane_id));
        }
        let max_step = self.doc.project().arrangement_steps().saturating_sub(1) as u32;
        self.workspace.arrange_mut().step = start_step.min(max_step);
        self.select_at_cursor();
        if let Some(block) = self.block(placement_id) {
            self.workspace.select_placement(Some(placement_id));
            if let Some(lane) = self.lane(block.lane) {
                self.set_selected_rack(RackRef::Rack(lane.rack));
            }
            if let Some(play) = block.as_play() {
                self.workspace.select_node(Some(play.node));
            }
            self.sync_pattern_pitch_for_switched_node(prev_node, self.workspace.pattern_scope());
            self.follow_deck();
        }
    }

    pub(super) fn pointer_set_param_normalized(
        &mut self,
        address: ParamRef,
        norm: f32,
    ) -> Result<Outcome> {
        let key = self.input.drag.param_key(address);
        let out = self.set_param_normalized_with_key(address, norm, Some(key))?;
        Ok(out)
    }
}
