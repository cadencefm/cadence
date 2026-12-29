//! Coordinate typed preference changes with the live session, workspace and host.
mod store;
use crate::{state, App, Edit, Outcome, SettingsDirKind};
use anyhow::Result;
use cadence_core::follow::FollowMode;
pub(crate) use store::{InputEdit, Preferences};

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
        self.preferences_mut().add_directory(kind, trimmed)?;
        self.maybe_persist_config();
        match kind {
            SettingsDirKind::SampleDirs => {
                self.reload_sample_library_from_config();
                self.set_status(format!(
                    "Added sample dir '{trimmed}' · {} sample{} indexed",
                    self.assets().sample_count(),
                    if self.assets().sample_count() == 1 {
                        ""
                    } else {
                        "s"
                    }
                ));
            }
            SettingsDirKind::PresetDirs => {
                let count = self.reload_presets_with_status();
                self.set_status(format!(
                    "Added preset dir '{trimmed}' · {count} presets discovered"
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn remove_config_dir(&mut self, kind: SettingsDirKind, idx: usize) -> bool {
        let Some(removed) = self.preferences_mut().remove_directory(kind, idx) else {
            return false;
        };
        self.maybe_persist_config();
        let owners = self.owners();
        owners.overlays.repair_settings(owners.preferences.get());
        match kind {
            SettingsDirKind::SampleDirs => {
                self.reload_sample_library_from_config();
                self.set_status(format!(
                    "Removed sample dir '{removed}' · {} samples indexed",
                    self.assets().sample_count()
                ));
            }
            SettingsDirKind::PresetDirs => {
                let count = self.reload_presets_with_status();
                self.set_status(format!(
                    "Removed preset dir '{removed}' · {count} presets discovered"
                ));
            }
        }
        true
    }
    /// Apply persisted global user preferences (called on startup and after Settings edits).
    pub fn apply_config(&mut self, cfg: cadence_core::config::UserConfig) -> Result<()> {
        let recording = self.activate_config(Preferences::try_from(cfg)?)?;
        recording.add_to(self.feedback_mut());
        Ok(())
    }

    fn activate_config(&mut self, preferences: Preferences) -> Result<state::TakeEnd> {
        let cfg = preferences.get();
        let layout = self.prepare_config_layout(cfg.default_preset, cfg.show_output_monitor)?;
        let owners = self.owners();
        let recording = owners
            .session
            .arm_take(cfg.auto_record_takes, owners.io.as_ref())?;
        let prev_status = self.feedback_mut().suspend();
        self.apply_config_layout(layout);
        *self.preferences_mut() = preferences;
        self.use_midi_profile_from_settings();
        self.refresh_catalogs(state::CatalogRefresh::Settings);
        let follow = self.config().default_follow == FollowMode::Active;
        self.session_mut().enable_follow(follow);
        self.feedback_mut().restore(prev_status);
        Ok(recording)
    }

    /// Control whether routine Settings/window updates auto-save `config.json`.
    /// Disabled by the host when an existing `config.json` failed to parse on startup so
    /// background state persistence never overwrites a user's recoverable file until explicit save.
    pub fn set_config_persist_on_change(&mut self, persist: bool) {
        self.preferences_mut().automatic(persist);
    }

    pub(crate) fn cycle_top_bar_meter(&mut self, delta: i32) {
        self.preferences_mut().cycle_meter(delta);
        self.maybe_persist_config();
        self.set_status(format!(
            "Top-bar stereo meter → {}",
            self.config().top_bar_meter.label()
        ));
    }

    pub(crate) fn set_arrange_lane_meters_visible(&mut self, visible: bool) {
        self.preferences_mut().show_lane_meters(visible);
        self.maybe_persist_config();
        self.set_status(format!(
            "Score lane meters → {}",
            if visible { "On" } else { "Off" }
        ));
    }

    pub(crate) fn maybe_persist_config(&mut self) {
        // Unsuccessful background saves keep the sheet dirty for explicit retry.
        let owners = self.owners();
        let _ = owners.preferences.persist_if_enabled(owners.io);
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
            .preferences_mut()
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
        let Some(row) = self.overlays().settings().selected_core() else {
            return Ok(Outcome::default());
        };
        let mut out = Outcome::default();
        let monitor_visible = self.monitor_visible();
        match self.preferences_mut().edit(row, edit, monitor_visible)? {
            Effect::ProjectTiming(field) => return self.edit_project_timing(field, edit),
            Effect::Message(label) => self.set_status(label),
            Effect::Preset(index) => self.apply_layout_preset(index),
            Effect::Monitor(visible) => {
                out = self.set_monitor_visible(visible)?;
                self.preferences_mut().show_output(visible);
            }
            Effect::Follow(mode) => {
                self.session_mut().enable_follow(mode == FollowMode::Active);
                self.set_status(format!("Default follow: {}", mode.label()));
            }
            Effect::RecordTakes(armed) => {
                out = self.set_take_armed(armed)?;
                self.preferences_mut().record_takes(armed);
                self.set_status(format!(
                    "Auto-record takes: {} (live take {})",
                    if armed { "on" } else { "off" },
                    if self.session().takes().armed {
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
        let mut timing = self.doc().project().timing;
        let defaults = cadence_core::material::LiveTiming::default();
        let label = match field {
            Timing::Launch => {
                timing.launch = defaults.launch;
                format!(
                    "Reset Launch quantize → {}",
                    timing.launch.label(self.doc().project())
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

    /// One key puts back every setting, so ask first and name what can't be brought back.
    pub(crate) fn request_reset_config(&mut self) {
        let costs = self.midi_profile_reset_costs();
        self.open_confirm_overlay(crate::confirm::ConfirmAction::ResetSettings(costs));
    }

    /// The musician agreed to a reset that costs `agreed`. Ask again if it has come to cost
    /// something else, such as a control learned while the question was open.
    pub(crate) fn confirm_reset_config(&mut self, agreed: &[String]) -> Result<()> {
        if self.midi_profile_reset_costs() == agreed {
            return self.reset_config();
        }
        self.request_reset_config();
        Ok(())
    }

    fn reset_config(&mut self) -> Result<()> {
        let recording = self.activate_config(self.preferences().defaults_for_reset())?;
        self.reload_sample_library_from_config();
        let owners = self.owners();
        owners.overlays.repair_settings(owners.preferences.get());
        self.set_status("Settings reset to defaults");
        if let Some(key) = self.shortcut_hint(crate::commands::ChordVerb::SaveConfig) {
            self.feedback_mut()
                .append(&format!(" · {key} saves config.json"));
        }
        recording.add_to(self.feedback_mut());
        Ok(())
    }

    pub fn config_dirty(&self) -> bool {
        self.preferences().dirty()
    }

    pub fn save_config(&mut self) -> Result<()> {
        let owners = self.owners();
        let path = owners.preferences.save(owners.io)?;
        self.set_status(format!("Saved settings to {}", path.display()));
        Ok(())
    }
}
