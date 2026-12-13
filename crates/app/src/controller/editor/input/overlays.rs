//! Modal overlay and line-editor handlers for search, Help, Settings and inspection.
use super::*;
use crate::commands::{self as keymap, InspectVerb};
use crate::state::{CardMove, SettingsAction};

use crate::preferences::{Adjustment, Change, DirectoryEdit};
use cadence_core::config::UserConfig;

impl OverlayStack {
    pub(in crate::controller::editor) fn help_key(&mut self, key: KeyEvent) -> Reply {
        match self.handle_help_key(key) {
            state::HelpAction::Handled => Reply::Done,
            state::HelpAction::ToggleTransport => Reply::command(StudioCommand::PlayOrStopPreview),
        }
    }

    pub(in crate::controller::editor) fn settings_intent(
        &mut self,
        fields: &value_editor::Fields<'_>,
        config: &UserConfig,
        op: SettingsAction,
    ) -> Result<Reply> {
        use SettingsAction::*;
        let adjust = |edit| {
            self.settings()
                .selected_core()
                .map_or(Reply::Done, |row| Reply::Setting(Change::Row(row, edit)))
        };
        Ok(match op {
            Handled => Reply::Done,
            Submit(kind, path) => Reply::Setting(Change::Directory(kind, DirectoryEdit::Add(path))),
            Remove(kind, index) => {
                Reply::Setting(Change::Directory(kind, DirectoryEdit::Remove(index)))
            }
            PickFolder(kind) => Reply::SettingsFolder(kind),
            ResetConfig => Reply::ResetConfig,
            SaveConfig => Reply::Setting(Change::Save),
            PickCycleBoundary => Reply::CyclePicker,
            Adjust(direction, coarse) => adjust(Adjustment::step(direction, coarse)),
            ResetRow => adjust(Adjustment::Reset),
            Activate(active) => match active {
                SettingsRowTarget::Core(SettingsCoreRow::DefaultBpm) => {
                    fields.begin_settings_default_bpm_value_input(config, String::new())?
                }
                SettingsRowTarget::Core(SettingsCoreRow::DefaultRoot) => {
                    fields.begin_settings_default_root_value_input(config, String::new())?
                }
                SettingsRowTarget::Core(SettingsCoreRow::LateTolerance) => {
                    fields.begin_late_tolerance_value_input(String::new())?
                }
                SettingsRowTarget::Core(row) => {
                    Reply::Setting(Change::Row(row, Adjustment::step(1, false)))
                }
                SettingsRowTarget::AddDir(kind) => {
                    self.edit_directory(kind);
                    Reply::Message("Enter a directory path".into())
                }
                SettingsRowTarget::DirEntry(_, _) => Reply::Setting(Change::Save),
            },
        })
    }

    pub(in crate::controller::editor) fn inspect_key(&self, key: KeyEvent) -> Reply {
        let Some(binding) = keymap::resolve_inspect_binding(key.code) else {
            return Reply::Done;
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return Reply::Done;
        }
        let page = self.inspection_viewport().page();
        let motion = match binding.verb {
            InspectVerb::ReloadSamples => {
                return if matches!(
                    self.top(),
                    Some(ActiveOverlay::Card {
                        kind: OverlayCard::Assets,
                        ..
                    })
                ) {
                    Reply::command(Action::ReloadSamples)
                } else {
                    Reply::Done
                };
            }
            InspectVerb::ScrollDown => CardMove::By(1),
            InspectVerb::ScrollUp => CardMove::By(-1),
            InspectVerb::ScrollTop => CardMove::Top,
            InspectVerb::ScrollBottom => CardMove::Bottom,
            InspectVerb::PageUp => CardMove::By(-page),
            InspectVerb::PageDown => CardMove::By(page),
        };
        Reply::Card(motion)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_cancels_directory_entry_before_dismissing_the_settings_sheet() {
        let mut app = App::new_in_memory(Project::demo(), "settings.json".into()).unwrap();
        app.set_status("Previous inspection");
        app.apply(crate::StudioCommand::OpenSettings).unwrap();
        assert_eq!(app.status(), "Settings");
        app.press_keys(["a", "x", "Esc"]).unwrap();
        assert!(app.editor().show_settings());
        assert!(app.editor().overlays().settings().editing().is_none());
        assert_eq!(app.status(), "Directory entry cancelled");
        app.press_keys(["Esc"]).unwrap();
        assert!(!app.editor().show_settings());
        assert!(app.status().is_empty());
    }

    #[test]
    fn cards_start_at_their_own_position_and_dismiss_without_stale_prompts() {
        let mut app = App::new_in_memory(Project::demo(), "cards.json".into()).unwrap();
        app.apply(crate::StudioCommand::OpenHelp {
            tab: None,
            scroll: 3,
        })
        .unwrap();
        assert_eq!(app.editor().overlays().card_scroll(), Some(3));
        app.apply(crate::StudioCommand::OpenInspect).unwrap();
        assert_eq!(app.editor().overlays().card_scroll(), Some(0));
        app.apply(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::Dismiss),
        )
        .unwrap();
        assert!(app.status().is_empty());
        assert!(app.editor().overlays().card_scroll().is_none());
    }
}
