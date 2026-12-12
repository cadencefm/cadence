//! Modal overlay and line-editor key handlers (`Search`, `Help`, `Settings`, `Inspect`,
//! `Assets`, `Confirm`) driven by declarative tables in [`crate::keymap`].
use super::*;
use crate::commands::{self as keymap, ConfirmVerb, InspectVerb};
use crate::state::SettingsAction;

impl App {
    pub(crate) fn open_settings_overlay(&mut self) {
        self.open_settings_row(SettingsCoreRow::Theme);
    }

    pub(crate) fn open_settings_row(&mut self, row: SettingsCoreRow) {
        self.overlays.open_settings(row);
        self.feedback.show("Settings".into());
    }

    pub(super) fn handle_help_overlay(&mut self, key: KeyEvent) -> Result<Outcome> {
        match self.overlays.handle_help_key(key) {
            crate::state::HelpAction::Handled => Ok(Outcome::default()),
            crate::state::HelpAction::ToggleTransport => {
                self.apply_play(!self.session.performance().playing)
            }
        }
    }

    pub(super) fn handle_settings_overlay(&mut self, key: KeyEvent) -> Result<Outcome> {
        match self
            .overlays
            .handle_settings_key(self.preferences.get(), key)
        {
            SettingsAction::Handled => {}
            SettingsAction::Submit(kind, path) => {
                if let Err(error) = self.add_config_dir(kind, path) {
                    self.feedback.show(format!("{error:#}"));
                    return Ok(Outcome::default());
                }
                self.overlays.finish_directory();
                return Ok(Outcome {
                    samples_changed: kind == SettingsDirKind::SampleDirs,
                    ..Outcome::default()
                });
            }
            SettingsAction::Remove(kind, index) => {
                let removed = self.remove_config_dir(kind, index);
                return Ok(Outcome {
                    samples_changed: removed && kind == SettingsDirKind::SampleDirs,
                    ..Outcome::default()
                });
            }
            SettingsAction::PickFolder(request) => {
                self.feedback.show("Opening native folder picker…".into());
                return Ok(Outcome {
                    file_dialog: Some(request),
                    ..Outcome::default()
                });
            }
            SettingsAction::ResetConfig => self.reset_config()?,
            SettingsAction::SaveConfig => self.save_config()?,
            SettingsAction::PickCycleBoundary => return self.open_cycle_boundary_picker(),
            SettingsAction::Activate(active) => return self.activate_settings_row(active),
            SettingsAction::Adjust(direction, coarse) => {
                return self.adjust_setting(direction, coarse)
            }
            SettingsAction::ResetRow => return self.reset_focused_setting(),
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
                self.overlays.edit_directory(kind);
                self.feedback.show("Enter a directory path".into());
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
                    if !self.session.takes().needs_confirmation() {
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
                    self.feedback
                        .show("Choose a save path before continuing".into());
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
            ConfirmAction::Quit => {
                self.finish_take_for_exit()?;
                Ok(Outcome {
                    quit: true,
                    discard_recovery: true,
                    ..Outcome::default()
                })
            }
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
        assert!(app.overlays.settings().editing().is_none());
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
        app.apply_pointer_op(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::Dismiss),
        )
        .unwrap();
        assert!(app.status().is_empty());
        assert!(app.overlays.card_scroll().is_none());
    }
}
