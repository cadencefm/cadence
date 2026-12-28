//! Typed [`PointerOp`] execution across workspace chrome, decks, and overlays.
use super::*;

impl App {
    /// Apply one typed [`PointerOp`] through the session's authoritative controller paths.
    pub fn apply_pointer_op(&mut self, op: impl Into<PointerOp>) -> Result<Outcome> {
        let op = op.into();
        let is_scroll = matches!(
            op,
            PointerOp::Viewport(ViewportOp::ScrollDeck { .. } | ViewportOp::ScrollGraph { .. })
        );
        if self.project_replacement_pending()
            && !is_scroll
            && !matches!(op, PointerOp::Overlay(OverlayOp::Sheet(..)))
        {
            return Ok(Outcome::default());
        }
        let before = (!is_scroll).then(|| self.capture_cursor_follow_snapshot());
        // Typed continuous writes may share an address key even when a
        // caller has not bracketed them with an explicit drag generation.
        if !matches!(op, PointerOp::Drag(_)) && !self.input().drag().is_active() {
            self.break_coalesce();
        }
        let revision = self.revision();
        let res = op.dispatch(self);
        let after = self.revision();
        self.input_mut().observe_drag(revision, after);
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
        let owners = self.owners();
        let Some(top) = owners.overlays.top() else {
            return Ok(Outcome::default());
        };
        owners.feedback.dismissing(top);
        use crate::state::Dismissal;
        match self.overlays_mut().dismiss() {
            Dismissal::CancelPreview => return self.cancel_active_preview_browser(),
            Dismissal::CloseBrowser => return Ok(self.close_browser()),
            Dismissal::RestoreWorkflow => {
                self.cancel_workflow_origin();
                return Ok(self.stop_preview_audition_silent());
            }
            Dismissal::RestoreSearch => self.cancel_material_search(),
            Dismissal::RestorePrompt => self.feedback_mut().close_radial(),
            Dismissal::ReleaseNotes => return Ok(self.release_held()),
            Dismissal::StopAudition if self.is_any_auditioning() => return self.stop_audition(),
            Dismissal::StopAudition | Dismissal::Done => {}
        }
        Ok(Outcome::default())
    }

    pub(crate) fn select_arrange_placement(
        &mut self,
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    ) -> bool {
        let previous = self.selected_node();
        let owners = self.owners();
        if !owners
            .workspace
            .pick_placement(owners.doc.project(), lane_id, placement_id, start_step)
        {
            return false;
        }
        self.suspend_follow();
        self.finish_score_selection(previous);
        self.sync_mixer_scroll();
        true
    }

    pub(super) fn pointer_set_param_normalized(
        &mut self,
        address: ParamRef,
        norm: f32,
    ) -> Result<Outcome> {
        let key = self.input().drag().param_key(address);
        let out = self.set_param_normalized_with_key(address, norm, Some(key))?;
        Ok(out)
    }
}
