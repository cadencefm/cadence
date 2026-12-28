//! Top-level keyboard event entry points routing into [`App::evaluate_responder_stack`].
use super::*;
use crate::state::{ActiveOverlay, WorkspaceMode};

impl App {
    pub(crate) fn clear_entry_state(&mut self) {
        self.clear_browser();
        self.overlays_mut().clear_sheets();
        self.input_mut().enter_studio();
        self.workspace_mut().set_bloom_active(false);
    }

    pub fn release_held(&mut self) -> Outcome {
        self.capture_mut().release_jam_notes()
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
            self.break_coalesce();
            self.clear_midi_cc_rec_gesture();
        }
        if key.kind == KeyEventKind::Release {
            if let KeyCode::Char(c) = key.code {
                return Ok(self.capture_mut().release_jam_key(c));
            }
            return Ok(Outcome::default());
        }
        let before = self.capture_cursor_follow_snapshot();
        self.reset_active_overlay_scroll_for_key(key);
        let workspace_key = self.overlays().is_empty();
        let res = self.evaluate_responder_stack(key, sustain_notes);
        if workspace_key && !self.overlays().is_empty() {
            self.overlays_mut().begin_keyboard_session();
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

    pub(crate) fn execute_chord_verb(
        &mut self,
        verb: crate::commands::ChordVerb,
    ) -> Result<Outcome> {
        use crate::commands::ChordVerb;
        match verb {
            ChordVerb::Quit => Ok(self.request_quit()),
            ChordVerb::ToggleJam => {
                let mut pre_out = Outcome::default();
                if self.has_preview_browser() {
                    pre_out = self.cancel_active_preview_browser()?;
                }
                self.overlays_mut().clear();
                let mut out = if self.is_jam() {
                    self.leave_jam()
                } else {
                    self.enter_jam()
                };
                out.merge(pre_out);
                Ok(out)
            }
            ChordVerb::ZoomIn => {
                self.zoom_view(1);
                Ok(Outcome::default())
            }
            ChordVerb::ZoomOut => {
                self.zoom_view(-1);
                Ok(Outcome::default())
            }
            ChordVerb::ZoomReset => {
                self.zoom_view_reset();
                Ok(Outcome::default())
            }
            ChordVerb::OpenPalette => {
                self.open_palette(String::new());
                Ok(Outcome::default())
            }
            ChordVerb::ToggleHelp => {
                if matches!(
                    self.overlays().top(),
                    Some(ActiveOverlay::Card {
                        kind: OverlayCard::Help,
                        ..
                    })
                ) {
                    self.overlays_mut().close_help();
                } else {
                    self.open_help_overlay();
                }
                Ok(Outcome::default())
            }
            ChordVerb::Undo => {
                if self.session().staging().is_some_and(|s| !s.is_empty()) {
                    return self.pop_staged();
                }
                self.undo()
            }
            ChordVerb::Redo => self.redo(),
            ChordVerb::Cut => self.cut_selection(),
            ChordVerb::Copy => self.copy_selection(),
            ChordVerb::Paste => self.paste_selection(),
            ChordVerb::PasteInPlace => self.paste_in_place(),
            ChordVerb::SelectAllContext => self.select_all_context(),
            ChordVerb::OpenFileHubQuick => {
                self.open_file_hub(FileHubTab::Quick);
                Ok(Outcome::default())
            }
            ChordVerb::OpenSaveAs => {
                if self.take_focused() {
                    self.open_file_hub_for_take_save();
                } else if self.devices_focused() && self.capture().devices().tab == DevicesTab::Midi
                {
                    self.open_file_hub_for_midi_profile_save();
                } else {
                    self.open_file_hub(FileHubTab::Save);
                }
                Ok(Outcome::default())
            }
            ChordVerb::OpenExport => {
                self.open_file_hub(FileHubTab::Export);
                Ok(Outcome::default())
            }
            ChordVerb::OpenSongProperties => {
                self.open_song_properties(song_props::SongPropRow::Title, false);
                Ok(Outcome::default())
            }
            ChordVerb::OpenSettings => {
                self.open_settings_overlay();
                Ok(Outcome::default())
            }
            ChordVerb::BrowseSamples => self.browse_samples(),
            ChordVerb::BeginCreate => self.begin_create(),
            ChordVerb::NewProject => self.request_new_project(None),
            ChordVerb::SaveConfig => {
                self.save_config()?;
                Ok(Outcome::default())
            }
            ChordVerb::SaveActive => {
                if self.devices_focused() {
                    self.save_config()?;
                    return Ok(Outcome::default());
                }
                if self.take_focused() {
                    return self.save_take_action(None);
                }
                if self.doc().is_untitled() {
                    self.open_file_hub(FileHubTab::Save);
                    return Ok(Outcome::default());
                }
                self.apply_save(self.doc().save_path().clone())
            }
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
                self.overlays_mut().escape_help();
                return Ok(Outcome::default());
            }
            Some(ActiveOverlay::Settings) => {
                if self.overlays_mut().finish_directory() {
                    self.set_status("Directory entry cancelled");
                } else {
                    return self.dismiss_active_overlay();
                }
                return Ok(Outcome::default());
            }
            Some(ActiveOverlay::Confirm(_)) => {
                self.overlays_mut().take_confirm();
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
            return self.finish_staging(StageChoice::Discard);
        }
        if self.input().mode() == WorkspaceMode::Normal
            && self.take_focused()
            && (self.session().takes().visual_anchor.is_some()
                || self.session().takes().mark_start.is_some()
                || self.session().takes().mark_end.is_some())
        {
            self.session_mut().clear_take_marks();
            self.set_status("Cleared take range marks");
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

        if self.workspace().bloom().choosing_tuplet() {
            self.workspace_mut().cancel_tuplet();
            self.set_status("Cancelled tuplet split");
            return Ok(Outcome::default());
        }

        match self.input().mode() {
            WorkspaceMode::Normal => {
                if self.workspace().bloom().active() {
                    self.workspace_mut().set_bloom_active(false);
                    self.set_status("Phrase Bloom halo closed");
                    return Ok(Outcome::default());
                }
                let mut out = Outcome::default();
                if self.is_any_auditioning() {
                    out.merge(self.stop_audition()?);
                    return Ok(out);
                }
                self.back()
            }
            WorkspaceMode::Jam => Ok(self.leave_jam()),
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
