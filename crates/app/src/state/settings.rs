//! Settings owns row navigation and directory entry.
//! Device discovery, song timing and layout changes stay with their controllers.
use crate::commands::{
    resolve_property_binding, resolve_settings_binding, OverlaySubMode, PropertyVerb, SettingsVerb,
};
use crate::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, PropertySheet};
use cadence_core::config::UserConfig;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DirectoryDraft {
    pub kind: SettingsDirKind,
    pub replace: Option<usize>,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct SettingsUiState {
    cursor: usize,
    scroll_offset: Option<usize>,
    editing: Option<DirectoryDraft>,
}

pub(crate) enum SettingsAction {
    Handled,
    Submit(SettingsDirKind, Option<usize>, String),
    Remove(SettingsDirKind, usize),
    PickFolder(SettingsDirKind),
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
}

impl super::OverlayStack {
    pub fn settings(&self) -> &SettingsUiState {
        &self.settings
    }

    pub(crate) fn open_settings(&mut self, row: SettingsCoreRow) {
        self.settings.open(row);
        self.open_sheet(super::ActiveOverlay::Settings);
    }

    pub(crate) fn select_setting(
        &mut self,
        config: &UserConfig,
        row: usize,
    ) -> Option<SettingsRowTarget> {
        if !matches!(self.top(), Some(super::ActiveOverlay::Settings)) {
            return None;
        }
        self.rows.invalidate();
        self.settings.select(config, row)
    }

    pub(crate) fn handle_settings_key(
        &mut self,
        config: &UserConfig,
        key: KeyEvent,
    ) -> SettingsAction {
        if !matches!(self.top(), Some(super::ActiveOverlay::Settings)) {
            return SettingsAction::Handled;
        }
        self.rows.invalidate();
        self.settings.handle_key(config, key)
    }

    pub(crate) fn edit_directory(&mut self, kind: SettingsDirKind) {
        if matches!(self.top(), Some(super::ActiveOverlay::Settings)) {
            self.settings.begin_directory(kind);
        }
    }

    pub(crate) fn edit_directory_entry(
        &mut self,
        kind: SettingsDirKind,
        index: usize,
        initial: String,
    ) {
        if matches!(self.top(), Some(super::ActiveOverlay::Settings)) {
            self.settings.begin_directory_edit(kind, index, initial);
        }
    }

    pub(crate) fn finish_directory(&mut self) -> bool {
        self.settings.clear_editing()
    }

    pub(crate) fn scroll_settings(&mut self, config: &UserConfig, delta: isize) {
        self.settings.scroll(config, delta);
    }
    pub(crate) fn repair_settings(&mut self, config: &UserConfig) {
        self.settings.clamp(config);
    }
}

impl SettingsUiState {
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn scroll_offset(&self) -> Option<usize> {
        self.scroll_offset
    }
    pub(crate) fn editing(&self) -> Option<&DirectoryDraft> {
        self.editing.as_ref()
    }
    pub(crate) fn begin_directory(&mut self, kind: SettingsDirKind) {
        self.editing = Some(DirectoryDraft {
            kind,
            replace: None,
            text: String::new(),
        });
    }
    pub(crate) fn begin_directory_edit(
        &mut self,
        kind: SettingsDirKind,
        index: usize,
        initial: String,
    ) {
        self.editing = Some(DirectoryDraft {
            kind,
            replace: Some(index),
            text: initial,
        });
    }
    pub(crate) fn clear_editing(&mut self) -> bool {
        self.editing.take().is_some()
    }

    pub(crate) fn selected_row(&self, config: &UserConfig) -> Option<SettingsRowTarget> {
        let count = Self::row_count(config);
        if count == 0 {
            return None;
        }
        Self::rows(config).nth(self.cursor.min(count - 1))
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
        if let Some(draft) = &mut self.editing {
            match key.code {
                crate::commands::dialog::ACCEPT if key.kind == KeyEventKind::Press => {
                    return Action::Submit(draft.kind, draft.replace, draft.text.clone())
                }
                KeyCode::Backspace => {
                    draft.text.pop();
                }
                crate::commands::CLEAR_TEXT if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    draft.text.clear()
                }
                KeyCode::Char(c)
                    if !c.is_control()
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && draft.text.chars().count() < 512 =>
                {
                    draft.text.push(c)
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
                    Action::PickFolder(kind)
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
}
