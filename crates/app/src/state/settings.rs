//! Settings owns row navigation, directory entry and the config save policy.
//! Device discovery, song timing and layout changes stay with their controllers.
use crate::commands::{
    resolve_property_binding, resolve_settings_binding, OverlaySubMode, PropertyVerb, SettingsVerb,
};
use crate::{
    FileDialogRequest, HostIo, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, PropertySheet,
};
use cadence_core::config::UserConfig;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsDirKind {
    SampleDirs,
    PresetDirs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsCoreRow {
    Theme,
    FontFamily,
    UiScale,
    Preset,
    Monitor,
    TopBarMeter,
    ArrangeLaneMeters,
    Follow,
    AutoRecord,
    DefaultBpm,
    DefaultRoot,
    DefaultScale,
    LaunchQuantize,
    EditTiming,
    LateTolerance,
}

impl SettingsCoreRow {
    pub(crate) const ALL: [Self; 15] = [
        Self::Theme,
        Self::FontFamily,
        Self::UiScale,
        Self::Preset,
        Self::Monitor,
        Self::TopBarMeter,
        Self::ArrangeLaneMeters,
        Self::Follow,
        Self::AutoRecord,
        Self::DefaultBpm,
        Self::DefaultRoot,
        Self::DefaultScale,
        Self::LaunchQuantize,
        Self::EditTiming,
        Self::LateTolerance,
    ];

    pub(crate) fn index(self) -> usize {
        Self::ALL.iter().position(|&r| r == self).unwrap_or(0)
    }

    pub(crate) fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    pub(crate) fn group(self) -> &'static str {
        match self {
            Self::Theme | Self::FontFamily | Self::UiScale => "APPEARANCE",
            Self::Preset => "WORKSPACE",
            Self::Monitor | Self::TopBarMeter | Self::ArrangeLaneMeters => "MONITORING",
            Self::Follow | Self::AutoRecord => "TRANSPORT",
            Self::DefaultBpm | Self::DefaultRoot | Self::DefaultScale => "NEW PROJECT",
            Self::LaunchQuantize | Self::EditTiming | Self::LateTolerance => {
                "LIVE TIMING (PROJECT)"
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsRowTarget {
    Core(SettingsCoreRow),
    AddDir(SettingsDirKind),
    DirEntry(SettingsDirKind, usize),
}

impl SettingsRowTarget {
    pub(crate) fn group(self) -> &'static str {
        match self {
            Self::Core(row) => row.group(),
            Self::AddDir(_) | Self::DirEntry(_, _) => "ASSET DIRECTORIES",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SettingsUiState {
    cursor: usize,
    scroll_offset: Option<usize>,
    editing: Option<(SettingsDirKind, String)>,
    config_dirty: bool,
    persist_on_change: bool,
}

pub(crate) enum SettingsAction {
    Handled,
    Submit(SettingsDirKind, String),
    Remove(SettingsDirKind, usize),
    PickFolder(FileDialogRequest),
    ResetConfig,
    SaveConfig,
    Activate(SettingsRowTarget),
    Adjust(isize, bool),
    PickCycleBoundary,
    ResetRow,
}

impl SettingsDirKind {
    pub(crate) const ALL: [Self; 2] = [Self::SampleDirs, Self::PresetDirs];

    pub(crate) fn paths(self, config: &UserConfig) -> &[String] {
        match self {
            Self::SampleDirs => &config.sample_dirs,
            Self::PresetDirs => &config.preset_dirs,
        }
    }

    pub(crate) fn paths_mut(self, config: &mut UserConfig) -> &mut Vec<String> {
        match self {
            Self::SampleDirs => &mut config.sample_dirs,
            Self::PresetDirs => &mut config.preset_dirs,
        }
    }

    fn request(self) -> FileDialogRequest {
        match self {
            Self::SampleDirs => FileDialogRequest::PickSampleDir,
            Self::PresetDirs => FileDialogRequest::PickPresetDir,
        }
    }
}

impl SettingsUiState {
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn config_dirty(&self) -> bool {
        self.config_dirty
    }
    pub fn scroll_offset(&self) -> Option<usize> {
        self.scroll_offset
    }
    pub(crate) fn editing(&self) -> Option<&(SettingsDirKind, String)> {
        self.editing.as_ref()
    }
    pub(crate) fn begin_directory(&mut self, kind: SettingsDirKind) {
        self.editing = Some((kind, String::new()));
    }
    pub(crate) fn clear_editing(&mut self) -> bool {
        self.editing.take().is_some()
    }

    pub(crate) fn open(&mut self, row: SettingsCoreRow) {
        self.cursor = row.index();
        self.clear_editing();
        self.follow_cursor();
    }

    pub(crate) fn selected_core(&self) -> Option<SettingsCoreRow> {
        SettingsCoreRow::from_index(self.cursor)
    }

    pub(crate) fn follow_cursor(&mut self) {
        self.scroll_offset = None;
    }

    pub(crate) fn scroll(&mut self, config: &UserConfig, delta: isize) {
        let row = self
            .scroll_offset
            .unwrap_or(self.cursor)
            .saturating_add_signed(delta);
        self.scroll_offset = Some(row.min(Self::row_count(config).saturating_sub(1)));
    }

    fn row_count(config: &UserConfig) -> usize {
        SettingsCoreRow::ALL.len()
            + SettingsDirKind::ALL
                .into_iter()
                .map(|kind| 1 + kind.paths(config).len())
                .sum::<usize>()
    }

    pub(crate) fn rows(config: &UserConfig) -> impl Iterator<Item = SettingsRowTarget> + '_ {
        SettingsCoreRow::ALL
            .into_iter()
            .map(SettingsRowTarget::Core)
            .chain(SettingsDirKind::ALL.into_iter().flat_map(|kind| {
                std::iter::once(SettingsRowTarget::AddDir(kind)).chain(
                    (0..kind.paths(config).len())
                        .map(move |index| SettingsRowTarget::DirEntry(kind, index)),
                )
            }))
    }

    pub(crate) fn clamp(&mut self, config: &UserConfig) {
        let last = Self::row_count(config).saturating_sub(1);
        self.cursor = self.cursor.min(last);
        if let Some(scroll) = &mut self.scroll_offset {
            *scroll = (*scroll).min(last);
        }
    }

    pub(crate) fn select(&mut self, config: &UserConfig, row: usize) -> Option<SettingsRowTarget> {
        let next = Self::rows(config).nth(row)?;
        if row != self.cursor {
            self.clear_editing();
        }
        self.cursor = row;
        Some(next)
    }

    pub(crate) fn handle_key(&mut self, config: &UserConfig, key: KeyEvent) -> SettingsAction {
        use SettingsAction as Action;
        use SettingsRowTarget::{AddDir, Core, DirEntry};
        if let Some((kind, text)) = &mut self.editing {
            match key.code {
                KeyCode::Enter if key.kind == KeyEventKind::Press => {
                    return Action::Submit(*kind, text.clone())
                }
                KeyCode::Backspace => {
                    text.pop();
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => text.clear(),
                KeyCode::Char(c)
                    if !c.is_control()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && text.chars().count() < 512 =>
                {
                    text.push(c)
                }
                _ => {}
            }
            return Action::Handled;
        }
        self.clamp(config);
        let Some(active) = Self::rows(config).nth(self.cursor) else {
            return Action::Handled;
        };
        let repeat = key.kind == KeyEventKind::Repeat;
        if let Some(binding) = resolve_settings_binding(OverlaySubMode::Browse, key.code) {
            if repeat && !binding.repeatable {
                return Action::Handled;
            }
            return match (binding.verb, active) {
                (SettingsVerb::AddDir, AddDir(kind) | DirEntry(kind, _)) => {
                    Action::Activate(AddDir(kind))
                }
                (SettingsVerb::AddDir, Core(_)) => {
                    Action::Activate(AddDir(SettingsDirKind::SampleDirs))
                }
                (SettingsVerb::RemoveDir, DirEntry(kind, index)) => Action::Remove(kind, index),
                (SettingsVerb::PickFolderDialog, AddDir(kind) | DirEntry(kind, _)) => {
                    Action::PickFolder(kind.request())
                }
                (SettingsVerb::ResetConfig, _) => Action::ResetConfig,
                (SettingsVerb::SaveConfig, _) => Action::SaveConfig,
                _ => Action::Handled,
            };
        }
        let Some(binding) = resolve_property_binding(OverlaySubMode::Browse, key.code) else {
            return Action::Handled;
        };
        if repeat && !binding.repeatable {
            return Action::Handled;
        }
        match (binding.verb, active) {
            (PropertyVerb::Navigate(movement), _) => {
                let groups: Vec<_> = Self::rows(config).map(SettingsRowTarget::group).collect();
                PropertySheet::move_cursor(&mut self.cursor, &groups, movement);
                Action::Handled
            }
            (PropertyVerb::PickCycleBoundary, Core(SettingsCoreRow::LaunchQuantize)) => {
                Action::PickCycleBoundary
            }
            (PropertyVerb::ActivateRow, _) => Action::Activate(active),
            (PropertyVerb::Adjust(direction), Core(_)) => Action::Adjust(
                direction.into(),
                key.modifiers.contains(KeyModifiers::SHIFT),
            ),
            (PropertyVerb::ResetRow, Core(_)) => Action::ResetRow,
            _ => Action::Handled,
        }
    }

    pub(crate) fn preferences_loaded(&mut self) {
        self.config_dirty = false;
        self.persist_on_change = true;
    }

    pub(crate) fn set_persist_on_change(&mut self, enabled: bool) {
        self.persist_on_change = enabled;
    }
    pub(crate) fn mark_changed(&mut self) {
        self.config_dirty = true;
    }

    /// Keep a failed automatic save pending. A manual save propagates the
    /// HostIo error so the user can correct the destination.
    pub(crate) fn persist_if_enabled(
        &mut self,
        io: &dyn HostIo,
        config: &UserConfig,
    ) -> anyhow::Result<()> {
        self.mark_changed();
        if self.persist_on_change {
            self.save(io, config)?;
        }
        Ok(())
    }

    pub(crate) fn save(&mut self, io: &dyn HostIo, config: &UserConfig) -> anyhow::Result<PathBuf> {
        let path = io.save_user_config(config)?;
        self.config_dirty = false;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{App, MemoryHostIo, Project};
    use std::sync::Arc;

    #[test]
    fn failed_automatic_save_stays_dirty_until_a_valid_manual_save() {
        let io = MemoryHostIo::default();
        let mut settings = SettingsUiState::default();
        settings.preferences_loaded();
        let invalid = UserConfig {
            default_preset: 0,
            ..UserConfig::default()
        };
        assert!(settings.persist_if_enabled(&io, &invalid).is_err());
        assert!(settings.config_dirty());
        assert!(settings.save(&io, &invalid).is_err());
        assert!(settings.config_dirty());
        settings.save(&io, &UserConfig::default()).unwrap();
        assert!(!settings.config_dirty());
        assert!(io.saved_config().is_some());
    }

    #[test]
    fn recent_projects_follow_host_paths_and_the_manual_save_policy() {
        let io = Arc::new(MemoryHostIo::new("/virtual"));
        let mut app =
            App::new_with_host_io(Project::demo(), "session.json".into(), io.clone()).unwrap();
        app.apply_config(UserConfig::default()).unwrap();
        app.set_config_persist_on_change(false);
        app.record_recent_project(std::path::Path::new("songs/first.json"))
            .unwrap();
        app.record_recent_project(std::path::Path::new("second.json"))
            .unwrap();
        app.record_recent_project(std::path::Path::new("./songs/first.json"))
            .unwrap();
        assert!(io.saved_config().is_none());
        assert!(app.settings_ui().config_dirty());
        assert_eq!(
            app.config().recent_projects,
            [
                PathBuf::from("/virtual/songs/first.json"),
                PathBuf::from("/virtual/second.json"),
            ]
        );
        app.save_config().unwrap();
        assert_eq!(
            io.saved_config().unwrap().recent_projects,
            app.config().recent_projects
        );
        app.set_config_persist_on_change(true);
        app.record_recent_project(std::path::Path::new("third.json"))
            .unwrap();
        assert_eq!(
            io.saved_config().unwrap().recent_projects[0],
            PathBuf::from("/virtual/third.json")
        );
        assert!(!app.settings_ui().config_dirty());
    }

    #[test]
    fn invalid_preferences_cannot_change_the_workspace_or_enable_persistence() {
        let io = Arc::new(MemoryHostIo::new("/virtual"));
        let mut app =
            App::new_with_host_io(Project::demo(), "session.json".into(), io.clone()).unwrap();
        app.set_config_persist_on_change(false);
        let original = app.config().clone();
        let visible = app.monitor_visible();
        let invalid = UserConfig {
            ui_scale: f32::NAN,
            show_output_monitor: !visible,
            ..original.clone()
        };
        assert!(app.apply_config(invalid).is_err());
        assert_eq!(app.config(), &original);
        assert_eq!(app.monitor_visible(), visible);
        app.record_recent_project(std::path::Path::new("recovered.json"))
            .unwrap();
        assert!(io.saved_config().is_none());
    }

    #[test]
    fn resetting_preferences_preserves_the_hosts_manual_save_policy() {
        let io = Arc::new(MemoryHostIo::default());
        let mut app =
            App::new_with_host_io(Project::demo(), "manual.json".into(), io.clone()).unwrap();
        app.apply_config(UserConfig::default()).unwrap();
        app.set_config_persist_on_change(false);
        app.reset_config().unwrap();
        app.persist_window_state(1230, 812, false, false);
        assert!(app.settings_ui().config_dirty());
        assert!(io.saved_config().is_none());
        app.save_config().unwrap();
        assert!(!app.settings_ui().config_dirty());
        assert_eq!(io.saved_config().unwrap().window_width, Some(1230));
    }
}
