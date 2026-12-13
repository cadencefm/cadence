//! Physical and scripted keyboard entry share one responder.
use super::*;
use crate::state::{ActiveOverlay, WorkspaceMode};

impl App {
    pub(crate) fn clear_entry_state(&mut self) {
        self.clear_browser();
        self.editor.overlays.clear_sheets();
        self.editor.input.enter_studio();
        self.editor.workspace.set_bloom_active(false);
    }

    /// Handle an interactive keyboard event where `KeyEventKind::Release` follows `Press`,
    /// sustaining held Jam notes until key release.
    pub fn handle_key(&mut self, raw: KeyEvent) -> Result<Outcome> {
        let res = self.dispatch_key(raw, true);
        self.sync_viewports();
        res
    }

    /// Handle a scripted press-only keyboard event without `KeyEventKind::Release`,
    /// firing Jam notes as finite one-shots rather than holding them indefinitely.
    pub fn handle_script_key(&mut self, raw: KeyEvent) -> Result<Outcome> {
        let res = self.dispatch_key(raw, false);
        self.sync_viewports();
        res
    }

    fn dispatch_key(&mut self, raw: KeyEvent, sustain_notes: bool) -> Result<Outcome> {
        let key = normalize_shifted_key(raw);
        if key.kind == KeyEventKind::Press {
            self.clear_midi_cc_rec_gesture();
        }
        if key.kind == KeyEventKind::Release {
            return Ok(self.release_note_key(key.code));
        }
        let before = self.capture_cursor_follow_snapshot();
        self.reset_active_overlay_scroll_for_key(key);
        let workspace_key = self.overlays().is_empty();
        let res = self.route_press(key, sustain_notes);
        if workspace_key && !self.overlays().is_empty() {
            self.editor.overlays.begin_keyboard_session();
        }
        self.sync_follow_after_cursor_change(&before);
        res
    }

    pub(crate) fn chord_context(&self) -> crate::commands::ChordContext {
        use crate::commands::ChordContext;
        match self.overlays().top() {
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            }) => ChordContext::Help,
            Some(ActiveOverlay::Settings) => ChordContext::Settings,
            Some(ActiveOverlay::PresetBrowser(_) | ActiveOverlay::GrooveBrowser(_)) => {
                ChordContext::PreviewBrowser
            }
            Some(ActiveOverlay::SongProperties(sp)) if sp.title_buf.is_none() => {
                ChordContext::SongProperties
            }
            Some(_) => ChordContext::Other,
            None => match self.input().mode() {
                WorkspaceMode::Normal => ChordContext::Workspace,
                WorkspaceMode::Jam => ChordContext::Jam,
            },
        }
    }

    pub(crate) fn handle_escape(&mut self) -> Result<Outcome> {
        match self.overlays().top() {
            Some(ActiveOverlay::Search { .. }) => {
                self.cancel_material_search();
                return Ok(Outcome::default());
            }
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            }) => {
                self.editor.overlays.escape_help();
                return Ok(Outcome::default());
            }
            Some(ActiveOverlay::Settings) => {
                if self.editor.overlays.finish_directory() {
                    self.set_status("Directory entry cancelled");
                } else {
                    return self.dismiss_active_overlay();
                }
                return Ok(Outcome::default());
            }
            Some(ActiveOverlay::Confirm(_)) => {
                self.editor.overlays.take_confirm();
                self.set_status("Cancelled");
                return Ok(self.release_held());
            }
            Some(ActiveOverlay::Radial(_)) => {
                self.close_radial();
                return Ok(self.release_held());
            }
            Some(_) => return self.dismiss_active_overlay(),
            None => {}
        }

        if self.input().mode() == WorkspaceMode::Normal && self.midi().learn_target().is_some() {
            return Ok(self.toggle_midi_learn());
        }
        if self.input().mode() == WorkspaceMode::Normal && self.session().is_staging() {
            return self.apply(Action::FinishStaging {
                choice: StageChoice::Discard,
            });
        }
        if self.input().mode() == WorkspaceMode::Normal
            && self.take_focused()
            && (self.takes().visual_anchor.is_some()
                || self.takes().mark_start.is_some()
                || self.takes().mark_end.is_some())
        {
            self.take_clear_marks();
            return Ok(Outcome::default());
        }

        if self.input().mode() == WorkspaceMode::Normal
            && self.pattern_canvas_focused()
            && self.has_pattern_multi_selection()
        {
            self.clear_pattern_multi_selection();
            self.set_status("Cleared pattern selection");
            return Ok(Outcome::default());
        }
        if self.input().mode() == WorkspaceMode::Normal
            && self.arrange_canvas_focused()
            && self.has_arrange_multi_selection()
        {
            self.clear_arrange_multi_selection();
            self.set_status("Cleared arrangement selection");
            return Ok(Outcome::default());
        }

        if self.lenses().bloom().choosing_tuplet() {
            self.editor.workspace.cancel_tuplet();
            self.set_status("Cancelled tuplet split");
            return Ok(Outcome::default());
        }

        match self.input().mode() {
            WorkspaceMode::Normal => {
                if self.lenses().bloom().active() {
                    self.editor.workspace.set_bloom_active(false);
                    self.set_status("Phrase Bloom halo closed");
                    return Ok(Outcome::default());
                }
                let mut out = Outcome::default();
                if self.is_any_auditioning() {
                    out.merge(self.apply(Action::StopAudition)?);
                    return Ok(out);
                }
                self.back()
            }
            WorkspaceMode::Jam => self.apply(SessionCommand::jam(false)),
        }
    }

    pub fn dispatch_decoded_key(&mut self, key: DecodedKey) -> Result<Outcome> {
        if key.sustain {
            self.handle_key(key.event)
        } else {
            self.handle_script_key(key.event)
        }
    }

    pub fn press_key(&mut self, stroke: &str) -> Result<Outcome> {
        let key = parse_key_stroke(stroke)?;
        self.handle_script_key(key)
    }

    pub fn type_text(&mut self, text: &str) -> Result<Vec<Outcome>> {
        let seq = KeySequence::from_steps([KeyStep::text(text)])?;
        seq.decoded()
            .iter()
            .map(|&key| self.dispatch_decoded_key(key))
            .collect()
    }

    pub fn press_keys<I, S>(&mut self, steps: I) -> Result<Vec<Outcome>>
    where
        I: IntoIterator<Item = S>,
        S: Into<KeyStep>,
    {
        let seq = KeySequence::from_steps(steps)?;
        seq.decoded()
            .iter()
            .map(|&key| self.dispatch_decoded_key(key))
            .collect()
    }
}
