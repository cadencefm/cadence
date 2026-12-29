//! Modal overlay and line-editor key handlers (`Search`, `Help`, `Settings`, `Inspect`,
//! `Assets`, `Confirm`) driven by declarative tables in [`crate::keymap`].
use super::*;
use crate::commands::{self as keymap, InspectVerb};
use crate::state::{CardMove, SettingsAction};

impl App {
    pub(crate) fn open_settings_overlay(&mut self) {
        self.open_settings_row(SettingsCoreRow::Theme);
    }

    pub(crate) fn open_settings_row(&mut self, row: SettingsCoreRow) {
        self.overlays_mut().open_settings(row);
        self.set_status("Settings");
    }

    pub(super) fn handle_help_overlay(&mut self, key: KeyEvent) -> Result<Outcome> {
        match self.overlays_mut().handle_help_key(key) {
            crate::state::HelpAction::Handled => Ok(Outcome::default()),
            crate::state::HelpAction::ToggleTransport => {
                self.apply_play(!self.session().performance().playing)
            }
        }
    }

    pub(super) fn handle_settings_overlay(&mut self, key: KeyEvent) -> Result<Outcome> {
        let owners = self.owners();
        match owners
            .overlays
            .handle_settings_key(owners.preferences.get(), key)
        {
            SettingsAction::Handled => {}
            SettingsAction::Submit(kind, path) => {
                if let Err(error) = self.add_config_dir(kind, path) {
                    self.set_status(format!("{error:#}"));
                    return Ok(Outcome::default());
                }
                self.overlays_mut().finish_directory();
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
                self.set_status("Opening native folder picker…");
                return Ok(Outcome {
                    file_dialog: Some(request),
                    ..Outcome::default()
                });
            }
            SettingsAction::ResetConfig => self.request_reset_config(),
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
                self.overlays_mut().edit_directory(kind);
                self.set_status("Enter a directory path");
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
        let page = self.overlays().inspection_viewport().page();
        let motion = match binding.verb {
            InspectVerb::ReloadSamples => {
                return Ok(if self.show_assets() {
                    self.apply_reload_samples()
                } else {
                    Outcome::default()
                });
            }
            InspectVerb::ScrollDown => CardMove::By(1),
            InspectVerb::ScrollUp => CardMove::By(-1),
            InspectVerb::ScrollTop => CardMove::Top,
            InspectVerb::ScrollBottom => CardMove::Bottom,
            InspectVerb::PageUp => CardMove::By(-page),
            InspectVerb::PageDown => CardMove::By(page),
        };
        self.navigate_card(motion);
        Ok(Outcome::default())
    }

    pub(crate) fn navigate_card(&mut self, motion: CardMove) {
        if let Some(ActiveOverlay::Card { kind, .. }) = self.overlays().top() {
            let last = self.card_last_start(*kind);
            self.overlays_mut().move_card(motion, last);
        }
    }

    pub(super) fn handle_confirm_overlay(&mut self, key: KeyEvent) -> Result<Outcome> {
        let Some(binding) = keymap::resolve_confirm_binding(key.code) else {
            return Ok(Outcome::default());
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return Ok(Outcome::default());
        }
        self.respond_to_confirm(binding.verb)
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
        assert!(app.overlays().settings().editing().is_none());
        assert_eq!(app.status(), "Directory entry cancelled");
        app.press_keys(["Esc"]).unwrap();
        assert!(!app.show_settings());
        assert!(app.status().is_empty());
    }

    #[test]
    fn cards_start_at_their_own_position_and_dismiss_without_stale_prompts() {
        let mut app = App::new_in_memory(Project::demo(), "cards.json".into()).unwrap();
        app.open_help_view(None, 3);
        assert_eq!(app.overlays().card_scroll(), Some(3));
        app.open_card_overlay(OverlayCard::Inspect, 0);
        assert_eq!(app.overlays().card_scroll(), Some(0));
        app.apply_pointer_op(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::Dismiss),
        )
        .unwrap();
        assert!(app.status().is_empty());
        assert!(app.overlays().card_scroll().is_none());
    }
}
