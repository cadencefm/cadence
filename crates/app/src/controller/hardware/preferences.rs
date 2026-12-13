//! Coordinate typed preference changes with the live session, workspace and host.
mod store;
use crate::{HostIo, SettingsCoreRow, SettingsDirKind, TimingField as Timing};
use anyhow::Result;
use cadence_core::follow::FollowMode;
pub(crate) use store::{InputEdit, OutputEdit, Preferences};

pub(crate) enum DirectoryEdit {
    Add(String),
    Replace(usize, String),
    Remove(usize),
}

/// Only a committed preference change may refresh the configured preset roots.
pub(in crate::controller) struct PresetRootsChanged(());

#[derive(Clone, Copy)]
pub(in crate::controller) enum Adjustment {
    Move { direction: i32, coarse: bool },
    Reset,
}

pub(in crate::controller) enum Effect {
    Unchanged,
    SampleDirectory(String),
    PresetDirectory(String, PresetRootsChanged),
    Message(String),
    Preset(u8),
    Monitor(bool),
    Follow(FollowMode),
    RecordTakes(bool),
    ProjectTiming(crate::TimingChange),
}

pub(crate) enum SongDefault {
    Tempo(f64),
    Root(u8),
}

pub(in crate::controller) enum Change {
    Row(SettingsCoreRow, Adjustment),
    Theme(cadence_core::config::ThemeId),
    Song(SongDefault),
    Directory(SettingsDirKind, DirectoryEdit),
    Save,
}

impl Adjustment {
    pub(in crate::controller) fn step(dir: isize, coarse: bool) -> Self {
        Self::Move {
            direction: if dir >= 0 { 1 } else { -1 },
            coarse,
        }
    }
}

impl Preferences {
    pub(super) fn change(
        &mut self,
        io: &dyn HostIo,
        change: Change,
        monitor: bool,
    ) -> Result<Effect> {
        use Effect::*;
        let persist = matches!(change, Change::Theme(_) | Change::Directory(_, _));
        let effect = match change {
            Change::Save => Message(format!("Saved settings to {}", self.save(io)?.display())),
            Change::Row(row, edit) => self.edit(row, edit, monitor)?,
            Change::Theme(theme) => {
                self.theme(theme);
                Message(format!("Theme → {}", theme.label()))
            }
            Change::Song(value) => Message(match value {
                SongDefault::Tempo(bpm) => self.default_bpm(bpm)?,
                SongDefault::Root(midi) => self.default_root(midi)?,
            }),
            Change::Directory(kind, edit) => {
                let Some((verb, path)) = self.edit_directory(kind, edit)? else {
                    return Ok(Unchanged);
                };
                match kind {
                    SettingsDirKind::SampleDirs => {
                        SampleDirectory(format!("{verb} sample dir '{path}'"))
                    }
                    SettingsDirKind::PresetDirs => PresetDirectory(
                        format!("{verb} preset dir '{path}'"),
                        PresetRootsChanged(()),
                    ),
                }
            }
        };
        if persist {
            self.persist_if_enabled(io)?
        }
        Ok(effect)
    }

    pub(super) fn replace(&mut self, next: Self) -> Option<PresetRootsChanged> {
        let changed = self.get().preset_dirs != next.get().preset_dirs;
        *self = next;
        changed.then_some(PresetRootsChanged(()))
    }
}
