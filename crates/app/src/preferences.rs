//! Coordinate typed preference changes with the live session, workspace and host.
mod store;
use crate::{state, App, Edit, Outcome, SettingsDirKind};
use anyhow::Result;
use cadence_core::follow::FollowMode;
pub(crate) use store::{InputEdit, OutputEdit, Preferences};

#[derive(Clone, Copy)]
enum Adjustment {
    Move { direction: i32, coarse: bool },
    Reset,
}

enum Timing {
    Launch,
    Edits,
    Tolerance,
}
enum Effect {
    Message(String),
    Preset(u8),
    Monitor(bool),
    Follow(FollowMode),
    RecordTakes(bool),
    ProjectTiming(Timing),
}

impl App {
    pub(crate) fn add_config_dir(&mut self, kind: SettingsDirKind, raw: String) -> Result<()> {
        let trimmed = raw.trim();
        self.preferences.add_directory(kind, trimmed)?;
        self.maybe_persist_config();
        match kind {
            SettingsDirKind::SampleDirs => {
                self.reload_sample_library_from_config();
                self.feedback.show(format!(
                    "Added sample dir '{trimmed}' · {} sample{} indexed",
                    self.assets.sample_count(),
                    if self.assets.sample_count() == 1 {
                        ""
                    } else {
                        "s"
                    }
                ));
            }
            SettingsDirKind::PresetDirs => {
                self.refresh_catalogs(state::CatalogRefresh::Settings);
                let count = self.presets().entries().len();
                self.feedback.show(format!(
                    "Added preset dir '{trimmed}' · {count} presets discovered"
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn remove_config_dir(&mut self, kind: SettingsDirKind, idx: usize) -> bool {
        let Some(removed) = self.preferences.remove_directory(kind, idx) else {
            return false;
        };
        self.maybe_persist_config();
        self.overlays.repair_settings(self.preferences.get());
        match kind {
            SettingsDirKind::SampleDirs => {
                self.reload_sample_library_from_config();
                self.feedback.show(format!(
                    "Removed sample dir '{removed}' · {} samples indexed",
                    self.assets.sample_count()
                ));
            }
            SettingsDirKind::PresetDirs => {
                self.refresh_catalogs(state::CatalogRefresh::Settings);
                let count = self.presets().entries().len();
                self.feedback.show(format!(
                    "Removed preset dir '{removed}' · {count} presets discovered"
                ));
            }
        }
        true
    }
    /// Apply persisted global user preferences (called on startup and after Settings edits).
    pub fn apply_config(&mut self, cfg: cadence_core::config::UserConfig) -> Result<()> {
        self.activate_config(Preferences::try_from(cfg)?)
    }

    fn activate_config(&mut self, preferences: Preferences) -> Result<()> {
        let cfg = preferences.get();
        self.preferences.check_replacement(cfg, self.recording())?;
        let layout = self.prepare_config_layout(cfg.default_preset, cfg.show_output_monitor)?;
        self.session
            .arm_take(cfg.auto_record_takes, self.io.as_ref())?;
        let preset_dirs_changed = self.config().preset_dirs != cfg.preset_dirs;
        let prev_status = self.feedback.suspend();
        self.apply_config_layout(layout);
        self.preferences = preferences;
        let profile = self
            .config()
            .midi_profile_path
            .as_deref()
            .and_then(|path| self.io.load_midi_profile(path).ok());
        self.activate_midi_profile(profile);
        if preset_dirs_changed {
            self.refresh_catalogs(state::CatalogRefresh::Settings);
        }
        self.session
            .enable_follow(self.config().default_follow == FollowMode::Active);
        self.feedback.restore(prev_status);
        Ok(())
    }

    /// Control whether routine Settings/window updates auto-save `config.json`.
    /// Disabled by the host when an existing `config.json` failed to parse on startup so
    /// background state persistence never overwrites a user's recoverable file until explicit save.
    pub fn set_config_persist_on_change(&mut self, persist: bool) {
        self.preferences.automatic(persist);
    }

    pub(crate) fn cycle_top_bar_meter(&mut self, delta: i32) {
        self.preferences.cycle_meter(delta);
        self.maybe_persist_config();
        self.feedback.show(format!(
            "Top-bar stereo meter → {}",
            self.config().top_bar_meter.label()
        ));
    }

    pub(crate) fn set_arrange_lane_meters_visible(&mut self, visible: bool) {
        self.preferences.show_lane_meters(visible);
        self.maybe_persist_config();
        self.feedback.show(format!(
            "Score lane meters → {}",
            if visible { "On" } else { "Off" }
        ));
    }

    pub(crate) fn maybe_persist_config(&mut self) {
        // Unsuccessful background saves keep the sheet dirty for explicit retry.
        let _ = self.preferences.persist_if_enabled(self.io.as_ref());
    }

    /// Record and persist GUI window dimensions & maximized/fullscreen state cleanly on shutdown.
    pub fn persist_window_state(
        &mut self,
        width: u32,
        height: u32,
        maximized: bool,
        fullscreen: bool,
    ) {
        if self
            .preferences
            .remember_window(width, height, maximized, fullscreen)
        {
            self.maybe_persist_config();
        }
    }

    pub(crate) fn adjust_setting(&mut self, dir: isize, coarse: bool) -> Result<Outcome> {
        self.edit_setting(Adjustment::Move {
            direction: if dir >= 0 { 1 } else { -1 },
            coarse,
        })
    }

    pub(crate) fn reset_focused_setting(&mut self) -> Result<Outcome> {
        self.edit_setting(Adjustment::Reset)
    }

    fn edit_setting(&mut self, edit: Adjustment) -> Result<Outcome> {
        let Some(row) = self.overlays.settings().selected_core() else {
            return Ok(Outcome::default());
        };
        let mut out = Outcome::default();
        match self.preferences.edit(row, edit, self.monitor_visible())? {
            Effect::ProjectTiming(field) => return self.edit_project_timing(field, edit),
            Effect::Message(label) => self.feedback.show(label),
            Effect::Preset(index) => self.apply_layout_preset(index),
            Effect::Monitor(visible) => {
                out = self.set_monitor_visible(visible)?;
                self.preferences.show_output(visible);
            }
            Effect::Follow(mode) => {
                self.session.enable_follow(mode == FollowMode::Active);
                self.feedback
                    .show(format!("Default follow: {}", mode.label()));
            }
            Effect::RecordTakes(armed) => {
                out = self.set_take_armed(armed)?;
                self.preferences.record_takes(armed);
                self.feedback.show(format!(
                    "Auto-record takes: {} (live take {})",
                    if armed { "on" } else { "off" },
                    if self.session.takes().armed {
                        "armed"
                    } else {
                        "disarmed"
                    }
                ));
            }
        }
        Ok(out)
    }

    fn edit_project_timing(&mut self, field: Timing, edit: Adjustment) -> Result<Outcome> {
        if let Adjustment::Move { direction, .. } = edit {
            return match field {
                Timing::Launch => self.cycle_launch_boundary(direction as isize),
                Timing::Edits => self.toggle_edit_timing(),
                Timing::Tolerance => self.adjust_late_tolerance(direction as isize),
            };
        }
        let mut timing = self.doc.project().timing;
        let defaults = cadence_core::material::LiveTiming::default();
        let label = match field {
            Timing::Launch => {
                timing.launch = defaults.launch;
                format!(
                    "Reset Launch quantize → {}",
                    timing.launch.label(self.doc.project())
                )
            }
            Timing::Edits => {
                timing.edits = defaults.edits;
                "Reset Edit timing → default".into()
            }
            Timing::Tolerance => {
                timing.late_tolerance_steps = defaults.late_tolerance_steps;
                format!(
                    "Reset Late tolerance → {} steps",
                    timing.late_tolerance_steps
                )
            }
        };
        self.commit(vec![Edit::SetLiveTiming { timing }], label)
    }

    pub(crate) fn reset_config(&mut self) -> Result<()> {
        self.activate_config(self.preferences.defaults_for_reset())?;
        self.reload_sample_library_from_config();
        self.overlays.repair_settings(self.preferences.get());
        self.feedback.show("Settings reset to defaults".into());
        if let Some(key) = self.shortcut_hint(crate::commands::ChordVerb::SaveConfig) {
            self.feedback.append(&format!(" · {key} saves config.json"));
        }
        Ok(())
    }

    pub fn config_dirty(&self) -> bool {
        self.preferences.dirty()
    }

    pub fn save_config(&mut self) -> Result<()> {
        let path = self.preferences.save(self.io.as_ref())?;
        self.feedback
            .show(format!("Saved settings to {}", path.display()));
        Ok(())
    }
}
