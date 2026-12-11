//! Modal overlay and line-editor key handlers (`Search`, `Help`, `Settings`, `Inspect`,
//! `Assets`, `Confirm`) driven by declarative tables in [`crate::keymap`].
use super::*;
use crate::commands::{
    self as keymap, ConfirmVerb, HelpVerb, InspectVerb, OverlaySubMode, PropertyVerb, SettingsVerb,
};

impl App {
    pub(crate) fn open_settings_overlay(&mut self) {
        self.settings_ui.cursor = 0;
        self.settings_ui.clear_editing();
        self.settings_ui.scroll_offset = None;
        self.status = "Settings".into();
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
                    self.workspace.back.push(origin);
                    if self.workspace.back.len() > 32 {
                        self.workspace.back.remove(0);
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
        self.view_state.bank_material_scroll = 0;
        self.view_state.bank_material_follow_selection = true;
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
        let scroll = self.overlays.card_scroll().unwrap_or_default();
        if self.help_ui.searching {
            match key.code {
                KeyCode::Esc => {
                    self.help_ui.searching = false;
                    self.help_ui.query.clear();
                    self.overlays.scroll_card_to(0);
                }
                KeyCode::Enter | KeyCode::Tab => self.help_ui.searching = false,
                KeyCode::Backspace => {
                    self.help_ui.query.pop();
                    self.overlays.scroll_card_to(0);
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.help_ui.query.clear();
                    self.overlays.scroll_card_to(0);
                }
                KeyCode::Down => self.overlays.scroll_card_to((scroll + 1).min(max_scroll)),
                KeyCode::Up => self.overlays.scroll_card_to(scroll.saturating_sub(1)),
                KeyCode::Char(c)
                    if !c.is_control()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && self.help_ui.query.len() < 64 =>
                {
                    self.help_ui.query.push(c);
                    self.overlays.scroll_card_to(0);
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
                self.overlays.scroll_card_to(0);
            }
            HelpVerb::PrevTab => {
                self.help_ui.tab = (self.help_ui.tab + tabs - 1) % tabs;
                self.overlays.scroll_card_to(0);
            }
            HelpVerb::NextTab => {
                self.help_ui.tab = (self.help_ui.tab + 1) % tabs;
                self.overlays.scroll_card_to(0);
            }
            HelpVerb::TogglePlay => {
                return self.apply_play(!self.session.perf.playing);
            }
            HelpVerb::ScrollDown => {
                self.overlays.scroll_card_to((scroll + 1).min(max_scroll));
            }
            HelpVerb::ScrollUp => {
                self.overlays.scroll_card_to(scroll.saturating_sub(1));
            }
            HelpVerb::ScrollTop => self.overlays.scroll_card_to(0),
            HelpVerb::ScrollBottom => self.overlays.scroll_card_to(max_scroll),
            HelpVerb::PageUp => {
                self.overlays.scroll_card_to(scroll.saturating_sub(8));
            }
            HelpVerb::PageDown => {
                self.overlays.scroll_card_to((scroll + 8).min(max_scroll));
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
        let sub_mode = if self.settings_ui.editing_values {
            OverlaySubMode::Edit
        } else {
            OverlaySubMode::Browse
        };
        if let Some(binding) = keymap::resolve_settings_binding(sub_mode, key.code) {
            if key.kind == KeyEventKind::Repeat && !binding.repeatable {
                return Ok(Outcome::default());
            }
            match binding.verb {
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
            }
            return Ok(Outcome::default());
        }
        let Some(binding) = keymap::resolve_property_binding(sub_mode, key.code) else {
            return Ok(Outcome::default());
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return Ok(Outcome::default());
        }
        match binding.verb {
            PropertyVerb::Navigate(movement) => {
                let groups: Vec<_> = targets.iter().map(|t| t.group()).collect();
                PropertySheet::move_cursor(&mut self.settings_ui.cursor, &groups, movement);
            }
            PropertyVerb::PickCycleBoundary => {
                if active == SettingsRowTarget::Core(SettingsCoreRow::LaunchQuantize) {
                    return self.open_cycle_boundary_picker();
                }
            }
            PropertyVerb::ActivateRow => return self.activate_settings_row(active),
            PropertyVerb::Adjust(direction) => {
                if matches!(active, SettingsRowTarget::Core(_)) {
                    return self.adjust_setting(
                        isize::from(direction),
                        key.modifiers.contains(KeyModifiers::SHIFT),
                    );
                }
            }
            PropertyVerb::ResetRow => {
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
        let scroll = self.overlays.card_scroll().unwrap_or_default();
        match binding.verb {
            InspectVerb::ReloadSamples => {
                if self.show_assets() {
                    return Ok(self.apply_reload_samples());
                }
            }
            InspectVerb::ScrollDown => {
                self.overlays.scroll_card_to((scroll + 1).min(max_scroll));
            }
            InspectVerb::ScrollUp => {
                self.overlays.scroll_card_to(scroll.saturating_sub(1));
            }
            InspectVerb::ScrollTop => self.overlays.scroll_card_to(0),
            InspectVerb::ScrollBottom => self.overlays.scroll_card_to(max_scroll),
            InspectVerb::PageUp => {
                self.overlays.scroll_card_to(scroll.saturating_sub(12));
            }
            InspectVerb::PageDown => {
                self.overlays.scroll_card_to((scroll + 12).min(max_scroll));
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
            ConfirmVerb::SaveAndContinue => {
                if matches!(action, ConfirmAction::LoadTake(_)) {
                    if !self.has_unsaved_take_events() {
                        return Ok(Outcome::default());
                    }
                    self.overlays.take_confirm();
                    self.finish_active_take()?;
                    let mut out = self.save_take_action(None)?;
                    let next = self.execute_confirmed_action(action)?;
                    out.merge(next);
                    return Ok(out);
                }
                let supports_save = matches!(
                    action,
                    ConfirmAction::Quit
                        | ConfirmAction::New(_)
                        | ConfirmAction::Open(_)
                        | ConfirmAction::ImportExternal(_)
                );
                if !(supports_save && self.dirty()) {
                    return Ok(Outcome::default());
                }
                self.overlays.take_confirm();
                if self.doc.is_untitled() {
                    self.overlays.set_pending_confirm(action);
                    self.open_file_hub(FileHubTab::Save);
                    self.status = "Choose a save path before continuing".into();
                    return Ok(Outcome::default());
                }
                let mut out = self.apply_save(self.doc.save_path().clone())?;
                let next = self.execute_confirmed_action(action)?;
                out.merge(next);
                Ok(out)
            }
            ConfirmVerb::Confirm => {
                self.overlays.take_confirm();
                self.execute_confirmed_action(action)
            }
        }
    }

    pub(crate) fn execute_confirmed_action(&mut self, action: ConfirmAction) -> Result<Outcome> {
        match action {
            ConfirmAction::Quit => Ok(Outcome {
                quit: true,
                discard_recovery: true,
                ..Outcome::default()
            }),
            ConfirmAction::New(title) => self.apply_new(title),
            ConfirmAction::Open(path) => self.apply_load(path),
            ConfirmAction::ImportExternal(path) => self.apply_import_external(path),
            ConfirmAction::LoadTake(path) => {
                let out = self.load_take_action(path)?;
                self.overlays.take_file_hub();
                Ok(out)
            }
            ConfirmAction::DeleteRack(rack) => self.delete_rack_safe(rack),
            ConfirmAction::DeleteEffect(device) => self.apply_delete_effect(device),
            ConfirmAction::DeleteNode(node) => self.delete_node_safe(node),
            ConfirmAction::DeleteLane(lane) => self.delete_lane_safe(lane),
            ConfirmAction::DeleteSection(section) => self.delete_section_confirmed(section),
            ConfirmAction::DiscardTake => self.discard_take_action(),
            ConfirmAction::ClearMidiMappings => Ok(self.clear_user_midi_mappings()),
            ConfirmAction::SwitchMidiProfile(target_id) => {
                Ok(self.apply_builtin_midi_profile(&target_id, true))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_cancels_directory_entry_before_dismissing_the_settings_sheet() {
        let mut app = App::new_in_memory(Project::demo(), "settings.json".into()).unwrap();
        app.set_status("Previous inspection");
        app.open_settings_view();
        assert_eq!(app.status(), "Settings");
        app.press_keys(["a", "x", "Esc"]).unwrap();
        assert!(app.show_settings());
        assert!(app.settings_ui.editing.is_none());
        assert_eq!(app.status(), "Directory entry cancelled");
        app.press_keys(["Esc"]).unwrap();
        assert!(!app.show_settings());
        assert!(app.status().is_empty());
    }

    #[test]
    fn cards_start_at_their_own_position_and_dismiss_without_stale_prompts() {
        let mut app = App::new_in_memory(Project::demo(), "cards.json".into()).unwrap();
        app.open_help_view(None, 3);
        assert_eq!(app.overlays.card_scroll(), Some(3));
        app.open_card_overlay(OverlayCard::Inspect, 0);
        assert_eq!(app.overlays.card_scroll(), Some(0));
        app.apply_pointer_op(PointerOp::DismissOverlay).unwrap();
        assert!(app.status().is_empty());
        assert!(app.overlays.card_scroll().is_none());
    }
}
