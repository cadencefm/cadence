//! Modal overlay and line-editor key handlers (`Search`, `Help`, `Settings`, `Inspect`,
//! `Assets`, `Tutorial`, `Confirm`) driven by declarative tables in [`crate::keymap`].
use super::*;
use crate::commands::{
    self as keymap, ConfirmVerb, HelpVerb, InspectVerb, OverlaySubMode, SettingsVerb, TutorialVerb,
};

impl App {
    pub(crate) fn open_settings_overlay(&mut self) {
        self.settings_ui.cursor = 0;
        self.settings_ui.editing_values = false;
        self.open_sheet_overlay(crate::state::ActiveOverlay::Settings);
    }

    pub(super) fn handle_search_overlay(&mut self, key: KeyEvent) -> Result<Outcome> {
        let Some(mut query) = self.overlays.search_query().map(str::to_owned) else {
            return Ok(Outcome::default());
        };
        match key.code {
            KeyCode::Enter => {
                self.query = query;
                if let Some((_, Some(origin))) = self.overlays.take_search() {
                    self.back.push(origin);
                    if self.back.len() > 32 {
                        self.back.remove(0);
                    }
                }
                return Ok(Outcome::default());
            }
            KeyCode::Backspace => {
                query.pop();
            }
            KeyCode::Up => self.move_selection(-1),
            KeyCode::Down => self.move_selection(1),
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => query.clear(),
            KeyCode::Char(c)
                if !c.is_control()
                    && !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                    && query.len() < 80 =>
            {
                query.push(c);
            }
            _ => {}
        }
        if let Some(slot) = self.overlays.search_query_mut() {
            *slot = query;
        }
        let first = self.visible_nodes().first().map(|n| n.id);
        if !self
            .visible_nodes()
            .iter()
            .any(|n| Some(n.id) == self.selected_node)
        {
            self.select_library_node(first);
        }
        Ok(Outcome::default())
    }

    pub(super) fn handle_help_overlay(&mut self, key: KeyEvent) -> Result<Outcome> {
        let max_scroll = self.help_entry_count().saturating_sub(1);
        if self.help_ui.searching {
            match key.code {
                KeyCode::Esc => {
                    self.help_ui.searching = false;
                    self.help_ui.query.clear();
                    self.help_ui.overlay_scroll = 0;
                }
                KeyCode::Enter | KeyCode::Tab => self.help_ui.searching = false,
                KeyCode::Backspace => {
                    self.help_ui.query.pop();
                    self.help_ui.overlay_scroll = 0;
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.help_ui.query.clear();
                    self.help_ui.overlay_scroll = 0;
                }
                KeyCode::Down => {
                    self.help_ui.overlay_scroll = (self.help_ui.overlay_scroll + 1).min(max_scroll)
                }
                KeyCode::Up => {
                    self.help_ui.overlay_scroll = self.help_ui.overlay_scroll.saturating_sub(1)
                }
                KeyCode::Char(c)
                    if !c.is_control()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && self.help_ui.query.len() < 64 =>
                {
                    self.help_ui.query.push(c);
                    self.help_ui.overlay_scroll = 0;
                }
                _ => {}
            }
            return Ok(Outcome::default());
        }
        let Some(binding) = keymap::resolve_help_binding(key.code) else {
            return Ok(Outcome::default());
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return Ok(Outcome::default());
        }
        let tabs = crate::view::HelpTab::ALL.len();
        match binding.verb {
            HelpVerb::Close => {
                self.help_ui.searching = false;
                self.help_ui.query.clear();
                self.overlays.pop();
            }
            HelpVerb::StartSearch => {
                self.help_ui.searching = true;
                self.help_ui.overlay_scroll = 0;
            }
            HelpVerb::PrevTab => {
                self.help_ui.tab = (self.help_ui.tab + tabs - 1) % tabs;
                self.help_ui.overlay_scroll = 0;
            }
            HelpVerb::NextTab => {
                self.help_ui.tab = (self.help_ui.tab + 1) % tabs;
                self.help_ui.overlay_scroll = 0;
            }
            HelpVerb::TogglePlay => {
                return self.apply(Action::Play {
                    playing: !self.live.playing,
                });
            }
            HelpVerb::ScrollDown => {
                self.help_ui.overlay_scroll = (self.help_ui.overlay_scroll + 1).min(max_scroll);
            }
            HelpVerb::ScrollUp => {
                self.help_ui.overlay_scroll = self.help_ui.overlay_scroll.saturating_sub(1);
            }
            HelpVerb::ScrollTop => self.help_ui.overlay_scroll = 0,
            HelpVerb::ScrollBottom => self.help_ui.overlay_scroll = max_scroll,
            HelpVerb::PageUp => {
                self.help_ui.overlay_scroll = self.help_ui.overlay_scroll.saturating_sub(8);
            }
            HelpVerb::PageDown => {
                self.help_ui.overlay_scroll = (self.help_ui.overlay_scroll + 8).min(max_scroll);
            }
        }
        Ok(Outcome::default())
    }

    pub(super) fn handle_settings_overlay(&mut self, key: KeyEvent) -> Result<Outcome> {
        if let Some((kind, mut buf)) = self.settings_ui.editing.take() {
            match key.code {
                KeyCode::Enter => {
                    if let Err(err) = self.add_config_dir(kind, buf.clone()) {
                        self.status = format!("{err:#}");
                        self.settings_ui.editing = Some((kind, buf));
                        return Ok(Outcome::default());
                    }
                    return Ok(Outcome {
                        samples_changed: kind == SettingsDirKind::SampleDirs,
                        ..Outcome::default()
                    });
                }
                KeyCode::Backspace => {
                    buf.pop();
                    self.settings_ui.editing = Some((kind, buf));
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    buf.clear();
                    self.settings_ui.editing = Some((kind, buf));
                }
                KeyCode::Char(c)
                    if !c.is_control()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && buf.len() < 512 =>
                {
                    buf.push(c);
                    self.settings_ui.editing = Some((kind, buf));
                }
                _ => {
                    self.settings_ui.editing = Some((kind, buf));
                }
            }
            return Ok(Outcome::default());
        }

        let targets = self.settings_row_targets();
        let max_idx = targets.len().saturating_sub(1);
        self.settings_ui.cursor = self.settings_ui.cursor.min(max_idx);
        let active = targets[self.settings_ui.cursor];
        let groups: Vec<&str> = targets.iter().map(|t| t.group()).collect();
        let sub_mode = if self.settings_ui.editing_values {
            OverlaySubMode::Edit
        } else {
            OverlaySubMode::Browse
        };
        let Some(binding) = keymap::resolve_settings_binding(sub_mode, key.code) else {
            return Ok(Outcome::default());
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return Ok(Outcome::default());
        }

        match binding.verb {
            SettingsVerb::EnterEdit => {
                self.settings_ui.editing_values = true;
                self.status =
                    "SETTINGS · EDIT · h/l adjust (H/L coarse) · j/k row · Bksp reset · Esc browse"
                        .into();
            }
            SettingsVerb::NextRow => {
                self.settings_ui.cursor = (self.settings_ui.cursor + 1).min(max_idx);
            }
            SettingsVerb::PrevRow => {
                self.settings_ui.cursor = self.settings_ui.cursor.saturating_sub(1);
            }
            SettingsVerb::FirstRow => {
                self.settings_ui.cursor = 0;
            }
            SettingsVerb::LastRow => {
                self.settings_ui.cursor = max_idx;
            }
            SettingsVerb::PageUp => {
                self.settings_ui.cursor = self.settings_ui.cursor.saturating_sub(6);
            }
            SettingsVerb::PageDown => {
                self.settings_ui.cursor = (self.settings_ui.cursor + 6).min(max_idx);
            }
            SettingsVerb::NextGroup => {
                if let Some(next) = crate::jump_group_index(&groups, self.settings_ui.cursor, true)
                {
                    self.settings_ui.cursor = next;
                }
            }
            SettingsVerb::PrevGroup => {
                if let Some(next) = crate::jump_group_index(&groups, self.settings_ui.cursor, false)
                {
                    self.settings_ui.cursor = next;
                }
            }
            SettingsVerb::PickCycleBoundary => {
                if active == SettingsRowTarget::Core(SettingsCoreRow::LaunchQuantize) {
                    return self.open_cycle_boundary_picker();
                }
            }
            SettingsVerb::AddDir => {
                let kind = match active {
                    SettingsRowTarget::AddDir(k) | SettingsRowTarget::DirEntry(k, _) => k,
                    SettingsRowTarget::Core(_) => SettingsDirKind::SampleDirs,
                };
                self.settings_ui.editing = Some((kind, String::new()));
                self.status = match kind {
                    SettingsDirKind::SampleDirs => {
                        "Type a sample directory path · Enter adds · Esc cancels".into()
                    }
                    SettingsDirKind::PresetDirs => {
                        "Type a preset directory path · Enter adds · Esc cancels".into()
                    }
                };
            }
            SettingsVerb::RemoveDir => {
                if let SettingsRowTarget::DirEntry(kind, idx) = active {
                    let removed = self.remove_config_dir(kind, idx);
                    return Ok(Outcome {
                        samples_changed: removed && kind == SettingsDirKind::SampleDirs,
                        ..Outcome::default()
                    });
                }
            }
            SettingsVerb::PickFolderDialog => {
                let req = match active {
                    SettingsRowTarget::AddDir(SettingsDirKind::SampleDirs)
                    | SettingsRowTarget::DirEntry(SettingsDirKind::SampleDirs, _) => {
                        Some(FileDialogRequest::PickSampleDir)
                    }
                    SettingsRowTarget::AddDir(SettingsDirKind::PresetDirs)
                    | SettingsRowTarget::DirEntry(SettingsDirKind::PresetDirs, _) => {
                        Some(FileDialogRequest::PickPresetDir)
                    }
                    SettingsRowTarget::Core(_) => None,
                };
                if let Some(req) = req {
                    self.status = "Opening native folder picker…".into();
                    return Ok(Outcome {
                        file_dialog: Some(req),
                        ..Outcome::default()
                    });
                }
            }
            SettingsVerb::ResetConfig => self.reset_config(),
            SettingsVerb::SaveConfig => {
                self.save_config()?;
            }
            SettingsVerb::ActivateRow => return self.activate_settings_row(active),
            SettingsVerb::Adjust { direction, coarse } => {
                if matches!(active, SettingsRowTarget::Core(_)) {
                    return self.adjust_setting(isize::from(direction), coarse);
                }
            }
            SettingsVerb::ResetRow => {
                if matches!(active, SettingsRowTarget::Core(_)) {
                    return self.reset_focused_setting();
                }
            }
        }
        Ok(Outcome::default())
    }

    pub(crate) fn activate_settings_row(&mut self, active: SettingsRowTarget) -> Result<Outcome> {
        match active {
            SettingsRowTarget::Core(SettingsCoreRow::DefaultBpm) => {
                return self.begin_settings_default_bpm_value_input(String::new());
            }
            SettingsRowTarget::Core(SettingsCoreRow::DefaultRoot) => {
                return self.begin_settings_default_root_value_input(String::new());
            }
            SettingsRowTarget::Core(SettingsCoreRow::LateTolerance) => {
                return self.begin_late_tolerance_value_input(String::new());
            }
            SettingsRowTarget::Core(_) => {
                return self.adjust_setting(1, false);
            }
            SettingsRowTarget::AddDir(kind) => {
                self.settings_ui.editing = Some((kind, String::new()));
                self.status = "Type directory path · Enter adds · Esc cancels".into();
            }
            SettingsRowTarget::DirEntry(_, _) => {
                self.save_config()?;
            }
        }
        Ok(Outcome::default())
    }

    pub(super) fn handle_inspect_overlay(&mut self, key: KeyEvent) -> Result<Outcome> {
        let Some(binding) = keymap::resolve_inspect_binding(key.code) else {
            return Ok(Outcome::default());
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return Ok(Outcome::default());
        }
        let max_scroll = self.inspect_overlay_lines().len().saturating_sub(1);
        match binding.verb {
            InspectVerb::ReloadSamples => {
                if self.show_assets() {
                    return self.apply(Action::ReloadSamples);
                }
            }
            InspectVerb::ScrollDown => {
                self.help_ui.overlay_scroll = (self.help_ui.overlay_scroll + 1).min(max_scroll);
            }
            InspectVerb::ScrollUp => {
                self.help_ui.overlay_scroll = self.help_ui.overlay_scroll.saturating_sub(1);
            }
            InspectVerb::ScrollTop => self.help_ui.overlay_scroll = 0,
            InspectVerb::ScrollBottom => self.help_ui.overlay_scroll = max_scroll,
            InspectVerb::PageUp => {
                self.help_ui.overlay_scroll = self.help_ui.overlay_scroll.saturating_sub(12);
            }
            InspectVerb::PageDown => {
                self.help_ui.overlay_scroll = (self.help_ui.overlay_scroll + 12).min(max_scroll);
            }
        }
        Ok(Outcome::default())
    }

    pub(super) fn handle_tutorial_overlay(&mut self, key: KeyEvent) -> Result<Outcome> {
        let Some(binding) = keymap::resolve_tutorial_binding(key.code) else {
            return Ok(Outcome::default());
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return Ok(Outcome::default());
        }
        match binding.verb {
            TutorialVerb::NextLesson => {
                self.help_ui.tutorial_step =
                    (self.help_ui.tutorial_step + 1).min(TUTORIAL.len().saturating_sub(1));
            }
            TutorialVerb::PrevLesson => {
                self.help_ui.tutorial_step = self.help_ui.tutorial_step.saturating_sub(1);
            }
            TutorialVerb::TryCommand => {
                self.open_palette(TUTORIAL[self.help_ui.tutorial_step].2.into());
            }
        }
        Ok(Outcome::default())
    }

    pub(crate) fn handle_confirm_overlay(
        &mut self,
        action: ConfirmAction,
        key: KeyEvent,
    ) -> Result<Outcome> {
        let Some(binding) = keymap::resolve_confirm_binding(key.code) else {
            return Ok(Outcome::default());
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return Ok(Outcome::default());
        }
        match binding.verb {
            ConfirmVerb::SaveAndQuit => {
                if !(matches!(action, ConfirmAction::Quit) && self.dirty()) {
                    return Ok(Outcome::default());
                }
                self.overlays.take_confirm();
                if self.doc.is_untitled() {
                    self.open_file_hub(FileHubTab::Save);
                    return Ok(Outcome::default());
                }
                let mut out = self.apply(Action::Save {
                    path: self.doc.save_path().clone(),
                })?;
                out.quit = true;
                Ok(out)
            }
            ConfirmVerb::Confirm => {
                self.overlays.take_confirm();
                match action {
                    ConfirmAction::Quit => Ok(Outcome {
                        quit: true,
                        discard_recovery: true,
                        ..Outcome::default()
                    }),
                    ConfirmAction::New(title) => self.apply(Action::New { title }),
                    ConfirmAction::Open(path) => self.apply(Action::Load { path }),
                    ConfirmAction::ImportExternal(path) => {
                        self.apply(Action::ImportExternal { path })
                    }
                    ConfirmAction::LoadTake(path) => {
                        let out = self.apply(Action::LoadTake { path })?;
                        self.overlays.take_file_hub();
                        Ok(out)
                    }
                    ConfirmAction::DeleteChannel(channel) => {
                        self.apply(Action::DeleteChannel { channel })
                    }
                    ConfirmAction::DeleteEffect(device) => {
                        self.apply(Action::DeleteEffect { device })
                    }
                    ConfirmAction::DeleteNode(node) => self.delete_node_safe(node),
                    ConfirmAction::DeleteLane(lane) => self.delete_lane_safe(lane),
                    ConfirmAction::DeleteSection(section) => self.delete_section_confirmed(section),
                    ConfirmAction::DeleteInstrument(instrument) => {
                        self.apply(Action::DeleteInstrument { instrument })
                    }
                    ConfirmAction::DiscardTake => self.apply(Action::DiscardTake),
                    ConfirmAction::ClearMidiMappings => Ok(self.clear_user_midi_mappings()),
                    ConfirmAction::SwitchMidiProfile(target_id) => {
                        Ok(self.apply_builtin_midi_profile(&target_id, true))
                    }
                }
            }
        }
    }
}
