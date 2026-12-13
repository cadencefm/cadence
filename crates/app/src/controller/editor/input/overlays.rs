//! Modal overlay and line-editor handlers for search, Help, Settings and inspection.
use super::*;
use crate::commands::{self as keymap, InspectVerb};
use crate::state::{CardMove, SettingsAction};

use crate::preferences::{Adjustment, Change, DirectoryEdit};
use cadence_core::config::UserConfig;

/// Narrow outcome of interacting with the Settings overlay.
pub(in crate::controller) enum SettingsOutcome {
    Done,
    Message(String),
    Setting(Change),
    PickFolder(SettingsDirKind),
    ResetConfig,
    CyclePicker,
    Prompt(value_editor::ValuePrompt),
}

/// Narrow outcome of a keystroke in an inspection or assets card overlay.
pub(in crate::controller) enum InspectKeyOutcome {
    Done,
    Card(CardMove),
    ReloadSamples,
}

impl OverlayStack {
    pub(in crate::controller::editor) fn help_key(&mut self, key: KeyEvent) -> state::HelpAction {
        self.handle_help_key(key)
    }

    pub(in crate::controller::editor) fn settings_intent(
        &mut self,
        fields: &value_editor::Fields<'_>,
        config: &UserConfig,
        op: SettingsAction,
    ) -> Result<SettingsOutcome> {
        use SettingsAction::*;
        let adjust = |edit| {
            self.settings()
                .selected_core()
                .map_or(SettingsOutcome::Done, |row| {
                    SettingsOutcome::Setting(Change::Row(row, edit))
                })
        };
        Ok(match op {
            Handled => SettingsOutcome::Done,
            Submit(kind, replace, path) => {
                let edit = match replace {
                    Some(index) => DirectoryEdit::Replace(index, path),
                    None => DirectoryEdit::Add(path),
                };
                SettingsOutcome::Setting(Change::Directory(kind, edit))
            }
            Remove(kind, index) => {
                SettingsOutcome::Setting(Change::Directory(kind, DirectoryEdit::Remove(index)))
            }
            PickFolder(kind) => SettingsOutcome::PickFolder(kind),
            ResetConfig => SettingsOutcome::ResetConfig,
            SaveConfig => SettingsOutcome::Setting(Change::Save),
            PickCycleBoundary => SettingsOutcome::CyclePicker,
            Adjust(direction, coarse) => adjust(Adjustment::step(direction, coarse)),
            ResetRow => adjust(Adjustment::Reset),
            Activate(active) => match active {
                SettingsRowTarget::Core(SettingsCoreRow::DefaultBpm) => SettingsOutcome::Prompt(
                    fields.begin_settings_default_bpm_value_input(config, String::new())?,
                ),
                SettingsRowTarget::Core(SettingsCoreRow::DefaultRoot) => SettingsOutcome::Prompt(
                    fields.begin_settings_default_root_value_input(config, String::new())?,
                ),
                SettingsRowTarget::Core(SettingsCoreRow::LateTolerance) => {
                    SettingsOutcome::Prompt(fields.begin_late_tolerance_value_input(String::new())?)
                }
                SettingsRowTarget::Core(row) => {
                    SettingsOutcome::Setting(Change::Row(row, Adjustment::step(1, false)))
                }
                SettingsRowTarget::AddDir(kind) => {
                    self.edit_directory(kind);
                    SettingsOutcome::Message("Enter a directory path".into())
                }
                SettingsRowTarget::DirEntry(kind, index) => {
                    if let Some(existing) = kind.paths(config).get(index).cloned() {
                        self.edit_directory_entry(kind, index, existing);
                        SettingsOutcome::Message("Edit directory path".into())
                    } else {
                        SettingsOutcome::Done
                    }
                }
            },
        })
    }

    pub(in crate::controller::editor) fn inspect_key(&self, key: KeyEvent) -> InspectKeyOutcome {
        let Some(binding) = keymap::resolve_inspect_binding(key.code) else {
            return InspectKeyOutcome::Done;
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return InspectKeyOutcome::Done;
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
                    InspectKeyOutcome::ReloadSamples
                } else {
                    InspectKeyOutcome::Done
                };
            }
            InspectVerb::ScrollDown => CardMove::By(1),
            InspectVerb::ScrollUp => CardMove::By(-1),
            InspectVerb::ScrollTop => CardMove::Top,
            InspectVerb::ScrollBottom => CardMove::Bottom,
            InspectVerb::PageUp => CardMove::By(-page),
            InspectVerb::PageDown => CardMove::By(page),
        };
        InspectKeyOutcome::Card(motion)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_cancels_directory_entry_before_dismissing_the_settings_sheet() {
        let mut app = App::new_in_memory(Project::demo(), "settings.json".into()).unwrap();
        app.set_status("Previous inspection");
        app.studio(crate::StudioCommand::OpenSettings).unwrap();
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
        app.studio(crate::StudioCommand::OpenHelp {
            tab: None,
            scroll: 3,
        })
        .unwrap();
        assert_eq!(app.editor().overlays().card_scroll(), Some(3));
        app.studio(crate::StudioCommand::OpenInspect).unwrap();
        assert_eq!(app.editor().overlays().card_scroll(), Some(0));
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::Dismiss),
        )
        .unwrap();
        assert!(app.status().is_empty());
        assert!(app.editor().overlays().card_scroll().is_none());
    }
}
