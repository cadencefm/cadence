//! Workspace cancellation and transient keyboard state.
use super::*;

pub(in crate::controller) struct KeyOrigin {
    anchors: workspace::ViewportAnchors,
    workspace_key: bool,
}

impl KeyOrigin {
    pub(in crate::controller::editor) fn begin(
        workspace: &workspace::Workspace,
        overlays: &mut OverlayStack,
        key: KeyEvent,
    ) -> Self {
        if key.code != commands::dialog::CANCEL {
            overlays.follow_cursor()
        }
        Self {
            anchors: workspace.viewport_anchors(),
            workspace_key: overlays.is_empty(),
        }
    }
    pub(in crate::controller::editor) fn finish(
        self,
        workspace: &mut workspace::Workspace,
        overlays: &mut OverlayStack,
    ) {
        if self.workspace_key && !overlays.is_empty() {
            overlays.begin_keyboard_session();
        }
        workspace.follow_changed_cursors(&self.anchors);
    }
}

impl workspace::Workspace {
    pub(in crate::controller::editor) fn cancel_workspace(
        &mut self,
        playback: &Playback,
        learning: bool,
    ) -> Reply {
        if learning {
            return Reply::Learn(None);
        }
        if playback.stage().is_active() {
            return Reply::command(Action::FinishStaging {
                choice: StageChoice::Discard,
            });
        }
        if self.focused_deck_kind() == Some(DeckKind::Take) {
            let take = playback.takes();
            if take.visual_anchor.is_some() || take.mark_start.is_some() || take.mark_end.is_some()
            {
                return Reply::command(Command::Take(TakeGesture::Clear));
            }
        }
        if self.pattern_canvas_focused() && self.has_pattern_multi_selection() {
            self.clear_pattern_selection();
            return Reply::Message("Cleared pattern selection".into());
        }
        if self.arrange_canvas_focused() && self.has_arrange_multi_selection() {
            self.clear_score_range();
            return Reply::Message("Cleared arrangement selection".into());
        }
        if self.bloom().choosing_tuplet() {
            self.cancel_tuplet();
            return Reply::Message("Cancelled tuplet split".into());
        }
        if self.bloom().active() {
            self.set_bloom_active(false);
            return Reply::Message("Phrase Bloom halo closed".into());
        }
        Reply::command(WorkspaceOp::Back)
    }
}

impl OverlayStack {
    pub(in crate::controller::editor) fn palette_selection(
        &mut self,
        selection: palette::Selection,
    ) -> Reply {
        use palette::Selection::*;
        if matches!(selection, Continue) {
            return Reply::Done;
        }
        self.take_palette();
        match selection {
            Run(command) => Reply::command(command),
            Cancel => Reply::Message("Action Palette closed".into()),
            NoMatch(query) if !query.is_empty() => {
                Reply::Message(format!("No matching action for '{query}'"))
            }
            _ => Reply::Done,
        }
    }
}
