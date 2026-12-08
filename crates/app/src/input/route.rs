//! Top-level keyboard event entry points routing into [`App::evaluate_responder_stack`].
use super::*;
use crate::radial::RadialLeader;
use crate::state::{ActiveOverlay, WorkspaceMode};

impl App {
    pub(crate) fn clear_entry_state(&mut self) {
        self.clear_browser();
        self.overlays.clear();
        self.input.workspace_mode = WorkspaceMode::Normal;
        self.view_state.pattern_compose.active = false;
        self.view_state.pattern_compose.tuplet_split_prompt = false;
        self.input.count = None;
    }

    pub fn release_held(&mut self) -> Outcome {
        Outcome {
            live_notes_off: self
                .input
                .held
                .drain(..)
                .map(|(_, instrument_id, midi)| InstrumentNoteOff {
                    instrument_id,
                    midi,
                })
                .collect(),
            ..Outcome::default()
        }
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
            self.doc.break_coalesce();
            self.clear_midi_cc_rec_gesture();
        }
        if key.kind == KeyEventKind::Release {
            if let KeyCode::Char(c) = key.code {
                let mut off = Vec::new();
                self.input.held.retain(|&(held_key, id, midi)| {
                    if held_key == c.to_ascii_lowercase() {
                        off.push(InstrumentNoteOff {
                            instrument_id: id,
                            midi,
                        });
                        false
                    } else {
                        true
                    }
                });
                return Ok(Outcome {
                    live_notes_off: off,
                    ..Outcome::default()
                });
            }
            return Ok(Outcome::default());
        }
        self.evaluate_responder_stack(key, sustain_notes)
    }

    pub(crate) fn chord_context(&self) -> crate::commands::ChordContext {
        use crate::commands::ChordContext;
        match self.overlays.top() {
            Some(ActiveOverlay::Help) => ChordContext::Help,
            Some(ActiveOverlay::Settings) => ChordContext::Settings,
            Some(ActiveOverlay::PresetBrowser(_) | ActiveOverlay::GrooveBrowser(_)) => {
                ChordContext::PreviewBrowser
            }
            Some(ActiveOverlay::SongProperties(sp)) if sp.title_buf.is_none() => {
                ChordContext::SongProperties
            }
            Some(_) => ChordContext::Other,
            None => match self.input.workspace_mode {
                WorkspaceMode::Normal | WorkspaceMode::Edit => ChordContext::Workspace,
                WorkspaceMode::Insert => ChordContext::Insert,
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
            ChordVerb::CancelOrQuit => {
                if self.overlays.is_empty() && self.input.workspace_mode == WorkspaceMode::Normal {
                    self.open_confirm_overlay(ConfirmAction::Quit);
                    return Ok(self.release_held());
                }
                if self.has_preview_browser() {
                    let mut out = self.cancel_active_preview_browser()?;
                    out.merge(self.release_held());
                    return Ok(out);
                }
                self.dismiss_transient_modals();
                self.input.workspace_mode = WorkspaceMode::Normal;
                self.view_state.pattern_compose.active = false;
                self.view_state.pattern_compose.tuplet_split_prompt = false;
                self.status = "Cancelled".into();
                let mut out = self.release_held();
                if self.has_preview_audition() {
                    out.merge(self.stop_preview_audition_silent());
                }
                Ok(out)
            }
            ChordVerb::ToggleJam => {
                self.input.count = None;
                let mut pre_out = Outcome::default();
                if self.has_preview_browser() {
                    pre_out = self.cancel_active_preview_browser()?;
                }
                self.overlays.clear();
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
                if matches!(self.overlays.top(), Some(ActiveOverlay::Help)) {
                    self.help_ui.searching = false;
                    self.help_ui.query.clear();
                    self.overlays.pop();
                } else {
                    self.open_help_overlay();
                }
                Ok(Outcome::default())
            }
            ChordVerb::Undo => {
                self.input.count = None;
                self.apply(Action::Undo)
            }
            ChordVerb::Redo => {
                self.input.count = None;
                self.apply(Action::Redo)
            }
            ChordVerb::OpenFileHubQuick => {
                self.open_file_hub(FileHubTab::Quick);
                Ok(Outcome::default())
            }
            ChordVerb::OpenSaveAs => {
                if self.take_focused() {
                    self.open_file_hub_for_take_save();
                } else if self.devices_focused() && self.devices.tab == DevicesTab::Midi {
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
                    return self.apply(Action::SaveTake { path: None });
                }
                if self.doc.is_untitled() {
                    self.open_file_hub(FileHubTab::Save);
                    return Ok(Outcome::default());
                }
                self.apply(Action::Save {
                    path: self.doc.save_path().clone(),
                })
            }
            ChordVerb::EnterWindowPrefix => {
                self.input.count = None;
                self.open_leader_radial(RadialLeader::Window);
                Ok(Outcome::default())
            }
            ChordVerb::FocusDeck(deck) => {
                self.overlays.clear();
                if matches!(
                    self.input.workspace_mode,
                    WorkspaceMode::Edit | WorkspaceMode::Insert
                ) {
                    self.input.workspace_mode = WorkspaceMode::Normal;
                }
                self.focus_docked_deck(deck)
            }
        }
    }

    pub(crate) fn handle_escape(&mut self) -> Result<Outcome> {
        match self.overlays.top() {
            Some(ActiveOverlay::Search { .. }) => {
                if let Some((_, origin)) = self.overlays.take_search() {
                    if let Some(orig) = origin {
                        self.restore_navigation(orig);
                    } else {
                        self.query.clear();
                    }
                }
                return Ok(Outcome::default());
            }
            Some(ActiveOverlay::Help) => {
                if self.help_ui.searching || !self.help_ui.query.is_empty() {
                    self.help_ui.searching = false;
                    self.help_ui.query.clear();
                    self.help_ui.overlay_scroll = 0;
                } else {
                    self.overlays.pop();
                }
                return Ok(Outcome::default());
            }
            Some(ActiveOverlay::Settings) => {
                if self.settings_ui.editing.is_some() {
                    self.settings_ui.editing = None;
                    self.status = "Directory entry cancelled".into();
                } else if self.settings_ui.editing_values {
                    self.settings_ui.editing_values = false;
                    self.status = "Settings · browse mode".into();
                } else {
                    self.overlays.pop();
                }
                return Ok(Outcome::default());
            }
            Some(ActiveOverlay::Confirm(_)) => {
                self.overlays.take_confirm();
                self.status = "Cancelled".into();
                return Ok(self.release_held());
            }
            Some(_) => {
                self.overlays.pop();
                return Ok(self.release_held());
            }
            None => {}
        }

        if matches!(
            self.input.workspace_mode,
            WorkspaceMode::Normal | WorkspaceMode::Edit
        ) && self.midi.learn.is_some()
        {
            return Ok(self.toggle_midi_learn());
        }
        if self.input.workspace_mode == WorkspaceMode::Normal && self.input.count.take().is_some() {
            self.status = "Count cleared".into();
            return Ok(Outcome::default());
        }
        if self.input.workspace_mode == WorkspaceMode::Normal && self.staging.is_some() {
            return self.apply(Action::FinishStaging {
                choice: StageChoice::Discard,
            });
        }
        if self.input.workspace_mode == WorkspaceMode::Normal
            && self.take_focused()
            && (self.takes.visual_anchor.is_some()
                || self.takes.mark_start.is_some()
                || self.takes.mark_end.is_some())
        {
            self.takes.visual_anchor = None;
            self.takes.mark_start = None;
            self.takes.mark_end = None;
            self.status = "Cleared take range marks".into();
            return Ok(Outcome::default());
        }

        if self.view_state.pattern_compose.tuplet_split_prompt {
            self.view_state.pattern_compose.tuplet_split_prompt = false;
            self.status = "Cancelled tuplet split".into();
            return Ok(Outcome::default());
        }

        match self.input.workspace_mode {
            WorkspaceMode::Normal => {
                if self.view_state.pattern_compose.active {
                    self.view_state.pattern_compose.active = false;
                    self.status = "NORMAL".into();
                    return Ok(Outcome::default());
                }
                self.back()
            }
            WorkspaceMode::Edit => {
                self.input.count = None;
                self.input.workspace_mode = WorkspaceMode::Normal;
                self.view_state.pattern_compose.active = false;
                let mut out = self.release_held();
                if self.is_any_auditioning() {
                    let stopped = self.stop_audition()?;
                    out.merge(stopped);
                }
                self.status = "NORMAL".into();
                Ok(out)
            }
            WorkspaceMode::Insert => {
                self.input.count = None;
                self.input.workspace_mode = WorkspaceMode::Normal;
                Ok(self.release_held())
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
