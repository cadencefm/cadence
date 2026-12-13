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

/// Narrow outcome of pressing Escape / Cancel on an active workspace deck.
pub(in crate::controller) enum CancelOutcome {
    CancelLearn,
    DiscardStage,
    ClearTake,
    Message(&'static str),
    Back,
}

/// Narrow outcome of a command palette selection.
pub(in crate::controller) enum PaletteOutcome {
    Done,
    Message(String),
    Run(StudioCommand),
}

impl workspace::Workspace {
    pub(in crate::controller::editor) fn cancel_workspace(
        &mut self,
        playback: &Playback,
        learning: bool,
    ) -> CancelOutcome {
        if learning {
            return CancelOutcome::CancelLearn;
        }
        if playback.stage().is_active() {
            return CancelOutcome::DiscardStage;
        }
        if self.focused_deck_kind() == Some(DeckKind::Take)
            && playback.takes().mark_range().is_some()
        {
            return CancelOutcome::ClearTake;
        }
        if self.pattern_canvas_focused() && self.has_pattern_multi_selection() {
            self.clear_pattern_selection();
            return CancelOutcome::Message("Cleared pattern selection");
        }
        if self.arrange_canvas_focused() && self.has_arrange_multi_selection() {
            self.clear_score_range();
            return CancelOutcome::Message("Cleared arrangement selection");
        }
        if self.bloom().choosing_tuplet() {
            self.cancel_tuplet();
            return CancelOutcome::Message("Cancelled tuplet split");
        }
        if self.bloom().active() {
            self.set_bloom_active(false);
            return CancelOutcome::Message("Phrase Bloom halo closed");
        }
        CancelOutcome::Back
    }
}

impl OverlayStack {
    pub(in crate::controller::editor) fn palette_selection(
        &mut self,
        selection: palette::Selection,
    ) -> PaletteOutcome {
        use palette::Selection::*;
        if matches!(selection, Continue) {
            return PaletteOutcome::Done;
        }
        self.take_palette();
        match selection {
            Run(command) => PaletteOutcome::Run(command),
            Cancel => PaletteOutcome::Message("Action Palette closed".into()),
            NoMatch(query) if !query.is_empty() => {
                PaletteOutcome::Message(format!("No matching action for '{query}'"))
            }
            _ => PaletteOutcome::Done,
        }
    }
}
