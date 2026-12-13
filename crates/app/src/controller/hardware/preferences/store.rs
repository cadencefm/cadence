//! Validated preferences and save policy. Writes use the injected host.
use super::{Adjustment, DirectoryEdit, Effect, Timing};
use crate::generation::Generation;
use crate::layout::WorkspacePreset;
use crate::state::{SettingsCoreRow as Row, SettingsDirKind};
use anyhow::{ensure, Context, Result};
use cadence_core::{
    config::{
        ThemeId, UserConfig, MAX_DEFAULT_ROOT_MIDI, MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH,
        MIN_DEFAULT_ROOT_MIDI, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, UI_SCALE_MAX, UI_SCALE_MIN,
    },
    dsp::{MAX_TEMPO_BPM, MIN_TEMPO_BPM},
    follow::FollowMode,
    midi_map::{MidiMapping, MidiPadMode, MidiProfile, MidiSource, MidiTarget, MidiValueMode},
    music::{cycle_scale, named_scale, note_name, scale_label},
    runtime::{
        AudioInputMode, InputMonitorMode, MAX_AUDIO_BUFFER_FRAMES, MAX_AUDIO_LATENCY_TRIM_MS,
        MAX_AUDIO_SAMPLE_RATE, MIN_AUDIO_BUFFER_FRAMES, MIN_AUDIO_LATENCY_TRIM_MS,
        MIN_AUDIO_SAMPLE_RATE,
    },
};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) struct Preferences {
    config: UserConfig,
    policy: SavePolicy,
    midi_generation: Generation,
}

/// Failed writes keep the pending edit available for a manual retry.
#[derive(Default)]
struct SavePolicy {
    dirty: bool,
    automatic: bool,
}

impl SavePolicy {
    fn persist(&mut self, io: &dyn crate::HostIo, config: &UserConfig) -> Result<()> {
        self.dirty = true;
        if self.automatic {
            self.save(io, config)?;
        }
        Ok(())
    }

    fn save(&mut self, io: &dyn crate::HostIo, config: &UserConfig) -> Result<PathBuf> {
        let path = io.save_user_config(config)?;
        self.dirty = false;
        Ok(path)
    }
}

impl TryFrom<UserConfig> for Preferences {
    type Error = anyhow::Error;
    fn try_from(config: UserConfig) -> Result<Self> {
        config.validate()?;
        Ok(Self {
            config,
            midi_generation: Generation::default(),
            policy: SavePolicy {
                dirty: false,
                automatic: true,
            },
        })
    }
}

pub(crate) enum OutputEdit {
    Device(Option<String>),
    SampleRate(Option<u32>),
    BufferSize(Option<u32>),
}

pub(crate) enum InputEdit {
    Device(Option<String>),
    Mode(AudioInputMode),
    Monitor(InputMonitorMode),
    Latency(f32),
}

pub(crate) struct InputUpdate {
    pub(crate) message: String,
    pub(crate) device_changed: bool,
    pub(crate) reconfigure: Option<cadence_core::runtime::AudioInputRequest>,
}

impl Preferences {
    pub(in crate::controller::hardware) fn defaults_for_reset(&self) -> Self {
        Self {
            config: UserConfig::default(),
            midi_generation: Generation::default(),
            policy: SavePolicy {
                dirty: true,
                automatic: self.policy.automatic,
            },
        }
    }

    pub(in crate::controller::hardware) fn automatic(&mut self, enabled: bool) {
        self.policy.automatic = enabled;
    }

    pub(crate) fn dirty(&self) -> bool {
        self.policy.dirty
    }

    pub(crate) fn persist_if_enabled(&mut self, io: &dyn crate::HostIo) -> Result<()> {
        self.policy.persist(io, &self.config)
    }

    pub(super) fn save(&mut self, io: &dyn crate::HostIo) -> Result<PathBuf> {
        self.policy.save(io, &self.config)
    }
    pub(crate) fn get(&self) -> &UserConfig {
        &self.config
    }

    pub(crate) fn record_recent(&mut self, path: PathBuf) {
        self.config.record_recent_project_canonical(path);
    }

    pub(super) fn edit_directory(
        &mut self,
        kind: SettingsDirKind,
        edit: DirectoryEdit,
    ) -> Result<Option<(&'static str, String)>> {
        let validate_dir = |raw: &str| -> Result<String> {
            const MAX_PATH_BYTES: usize = 512;
            let path = raw.trim();
            ensure!(
                !path.is_empty()
                    && path.len() <= MAX_PATH_BYTES
                    && !path.chars().any(char::is_control),
                "Directory path must be 1..={MAX_PATH_BYTES} printable bytes"
            );
            Ok(path.to_owned())
        };
        let paths = kind.paths_mut(&mut self.config);
        Ok(match edit {
            DirectoryEdit::Add(raw) => {
                let path = validate_dir(&raw)?;
                if paths.iter().any(|p| p == &path) {
                    return Ok(None);
                }
                paths.push(path.clone());
                Some(("Added", path))
            }
            DirectoryEdit::Replace(index, raw) => {
                let path = validate_dir(&raw)?;
                let Some(existing) = paths.get(index) else {
                    return Ok(None);
                };
                if existing == &path {
                    return Ok(None);
                }
                ensure!(
                    !paths
                        .iter()
                        .enumerate()
                        .any(|(i, p)| i != index && p == &path),
                    "Directory '{path}' is already configured"
                );
                paths[index] = path.clone();
                Some(("Updated", path))
            }
            DirectoryEdit::Remove(index) => {
                (index < paths.len()).then(|| ("Removed", paths.remove(index)))
            }
        })
    }

    pub(in crate::controller::hardware) fn remember_window(
        &mut self,
        width: u32,
        height: u32,
        maximized: bool,
        fullscreen: bool,
    ) -> bool {
        let w = Some(width.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH));
        let h = Some(height.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT));
        let cfg = &mut self.config;
        let changed = (w, h, maximized, fullscreen)
            != (
                cfg.window_width,
                cfg.window_height,
                cfg.window_maximized,
                cfg.window_fullscreen,
            );
        if changed {
            cfg.window_width = w;
            cfg.window_height = h;
            cfg.window_maximized = maximized;
            cfg.window_fullscreen = fullscreen;
        }
        changed
    }

    pub(super) fn theme(&mut self, theme: ThemeId) {
        self.config.theme = theme;
    }
    pub(in crate::controller::hardware) fn show_output(&mut self, visible: bool) {
        self.policy.dirty = true;
        self.config.show_output_monitor = visible;
    }
    pub(in crate::controller::hardware) fn record_takes(&mut self, armed: bool) {
        self.policy.dirty = true;
        self.config.auto_record_takes = armed;
    }

    pub(super) fn default_bpm(&mut self, bpm: f64) -> Result<String> {
        ensure!(
            (MIN_TEMPO_BPM..=MAX_TEMPO_BPM).contains(&bpm),
            "Invalid default tempo"
        );
        self.policy.dirty = true;
        self.config.default_bpm = bpm;
        Ok(format!("Default new-song BPM: {bpm:.0}"))
    }
    pub(super) fn default_root(&mut self, midi: u8) -> Result<String> {
        ensure!(
            (MIN_DEFAULT_ROOT_MIDI..=MAX_DEFAULT_ROOT_MIDI).contains(&midi),
            "Invalid default key"
        );
        self.policy.dirty = true;
        self.config.default_root_midi = midi;
        Ok(format!("Default new-song key: {}", note_name(midi)))
    }

    /// Apply a single row transition. Fallible live changes are written only after
    /// the responsible controller accepts the request.
    pub(super) fn edit(
        &mut self,
        row: Row,
        edit: Adjustment,
        monitor_visible: bool,
    ) -> Result<Effect> {
        use Effect::*;
        let (direction, coarse, reset) = match edit {
            Adjustment::Reset => (0, false, Some(UserConfig::default())),
            Adjustment::Move { direction, coarse } => (direction, coarse, None),
        };
        let defaults = reset.as_ref();
        let cfg = &mut self.config;
        let timing = |field| {
            ProjectTiming(match edit {
                Adjustment::Move { direction, .. } => {
                    crate::TimingChange::Nudge(field, direction, false)
                }
                Adjustment::Reset => crate::TimingChange::Reset(field),
            })
        };
        let result = match row {
            Row::Theme => {
                cfg.theme = defaults.map_or_else(|| cfg.theme.cycle(direction), |d| d.theme);
                Message(format!("Theme: {}", cfg.theme.label()))
            }
            Row::FontFamily => {
                cfg.font_family =
                    defaults.map_or_else(|| cfg.font_family.cycle(direction), |d| d.font_family);
                Message(format!("Font: {}", cfg.font_family.label()))
            }
            Row::UiScale => {
                const STEP: f32 = 0.05;
                cfg.ui_scale = defaults.map_or_else(
                    || {
                        let delta = direction as f32 * if coarse { 2.0 } else { 1.0 };
                        ((cfg.ui_scale / STEP + delta).round() * STEP)
                            .clamp(UI_SCALE_MIN, UI_SCALE_MAX)
                    },
                    |d| d.ui_scale,
                );
                Message(format!("UI Scale: {:.0}%", cfg.ui_scale * 100.0))
            }
            Row::Preset => {
                cfg.default_preset = defaults.map_or_else(
                    || {
                        let next = (i32::from(cfg.default_preset) - 1 + direction)
                            .rem_euclid(WorkspacePreset::ALL.len() as i32);
                        WorkspacePreset::ALL[next as usize].index()
                    },
                    |d| d.default_preset,
                );
                Preset(cfg.default_preset)
            }
            Row::Monitor => Monitor(defaults.map_or(!monitor_visible, |d| d.show_output_monitor)),
            Row::TopBarMeter => {
                cfg.top_bar_meter = defaults
                    .map_or_else(|| cfg.top_bar_meter.cycle(direction), |d| d.top_bar_meter);
                Message(format!(
                    "Top-bar stereo meter: {}",
                    cfg.top_bar_meter.label()
                ))
            }
            Row::ArrangeLaneMeters => {
                cfg.show_arrange_lane_meters = defaults
                    .map_or(!cfg.show_arrange_lane_meters, |d| {
                        d.show_arrange_lane_meters
                    });
                Message(format!(
                    "Score lane meters: {}",
                    if cfg.show_arrange_lane_meters {
                        "on"
                    } else {
                        "hidden"
                    }
                ))
            }
            Row::Follow => {
                cfg.default_follow = defaults.map_or_else(
                    || match cfg.default_follow {
                        FollowMode::Off => FollowMode::Active,
                        FollowMode::Active | FollowMode::Suspended => FollowMode::Off,
                    },
                    |d| d.default_follow,
                );
                Follow(cfg.default_follow)
            }
            Row::AutoRecord => {
                RecordTakes(defaults.map_or(!cfg.auto_record_takes, |d| d.auto_record_takes))
            }
            Row::DefaultBpm => {
                const COARSE_BPM: f64 = 10.0;
                let delta = f64::from(direction) * if coarse { COARSE_BPM } else { 1.0 };
                let bpm = defaults.map_or(
                    (cfg.default_bpm + delta).clamp(MIN_TEMPO_BPM, MAX_TEMPO_BPM),
                    |d| d.default_bpm,
                );
                Message(self.default_bpm(bpm)?)
            }
            Row::DefaultRoot => {
                const OCTAVE: i32 = 12;
                let delta = direction * if coarse { OCTAVE } else { 1 };
                let midi = defaults.map_or_else(
                    || {
                        (i32::from(cfg.default_root_midi) + delta)
                            .clamp(MIN_DEFAULT_ROOT_MIDI.into(), MAX_DEFAULT_ROOT_MIDI.into())
                            as u8
                    },
                    |d| d.default_root_midi,
                );
                Message(self.default_root(midi)?)
            }
            Row::DefaultScale => {
                const COARSE_SCALES: usize = 3;
                let scale = if let Some(default) = defaults {
                    cfg.default_scale.clone_from(&default.default_scale);
                    named_scale(&cfg.default_scale).context("Unknown default scale")?
                } else {
                    let current = named_scale(&cfg.default_scale).context("Unknown scale")?;
                    let mut next = cycle_scale(&current, direction as i8);
                    if coarse {
                        for _ in 1..COARSE_SCALES {
                            next = cycle_scale(next.intervals, direction as i8);
                        }
                    }
                    cfg.default_scale = next.id.into();
                    next.intervals.to_vec()
                };
                Message(format!("Default new-song scale: {}", scale_label(&scale)))
            }
            Row::LaunchQuantize => timing(Timing::Launch),
            Row::EditTiming => timing(Timing::Edits),
            Row::LateTolerance => timing(Timing::Tolerance),
        };
        if !matches!(result, ProjectTiming(_) | RecordTakes(_) | Monitor(_)) {
            self.policy.dirty = true;
        }
        Ok(result)
    }

    pub(crate) fn configure_output(
        &mut self,
        edit: &OutputEdit,
        recording: &crate::RecordingState,
    ) -> Result<()> {
        // Even reselecting the current output requests a stream restart.
        recording.require_inactive()?;
        match edit {
            OutputEdit::Device(name) => self.config.audio_output_device.clone_from(name),
            OutputEdit::SampleRate(rate) => {
                ensure!(
                    rate.is_none_or(
                        |v| (MIN_AUDIO_SAMPLE_RATE..=MAX_AUDIO_SAMPLE_RATE).contains(&v)
                    ),
                    "Unsupported audio sample rate"
                );
                self.config.audio_sample_rate = *rate;
            }
            OutputEdit::BufferSize(frames) => {
                ensure!(
                    frames.is_none_or(
                        |v| (MIN_AUDIO_BUFFER_FRAMES..=MAX_AUDIO_BUFFER_FRAMES).contains(&v)
                    ),
                    "Unsupported audio buffer size"
                );
                self.config.audio_buffer_size = *frames;
            }
        }
        Ok(())
    }

    fn check_input(
        &self,
        request: &cadence_core::runtime::AudioInputRequest,
        recording: &crate::RecordingState,
    ) -> Result<()> {
        if request.input_device != self.config.audio_input_device
            || request.mode != self.config.audio_input_mode
        {
            recording.require_inactive()?;
        }
        Ok(())
    }

    pub(in crate::controller::hardware) fn check_replacement(
        &self,
        next: &UserConfig,
        recording: &crate::RecordingState,
    ) -> Result<()> {
        if next.audio_stream_request() != self.config.audio_stream_request() {
            recording.require_inactive()?;
        }
        self.check_input(&next.audio_input_request(), recording)
    }

    /// A batch from the host and a single Devices edit go through the same
    /// validation. Publish only after the complete input request is accepted.
    pub(crate) fn configure_input(
        &mut self,
        edits: impl IntoIterator<Item = InputEdit>,
        recording: &crate::RecordingState,
    ) -> Result<Option<InputUpdate>> {
        let mut request = self.config.audio_input_request();
        let mut trim = self.config.audio_input_latency_ms;
        let mut device_changed = false;
        let mut reconfigure = false;
        let mut message = None;
        for change in edits {
            message = Some(match change {
                InputEdit::Device(device) => {
                    request.input_device = device;
                    device_changed = true;
                    reconfigure = true;
                    match &request.input_device {
                        Some(name) => format!("Audio Input → {name}"),
                        None => "Audio Input → None (input stream closed)".into(),
                    }
                }
                InputEdit::Mode(mode) => {
                    request.mode = mode;
                    reconfigure = true;
                    format!("Audio Input Mode → {}", mode.label())
                }
                InputEdit::Monitor(monitor) => {
                    request.monitor = monitor;
                    reconfigure = true;
                    format!("Input Monitor → {}", monitor.label())
                }
                InputEdit::Latency(ms) => {
                    const STEP_MS: f32 = 0.5;
                    ensure!(ms.is_finite(), "Recording latency trim must be finite");
                    let bounded = ms.clamp(MIN_AUDIO_LATENCY_TRIM_MS, MAX_AUDIO_LATENCY_TRIM_MS);
                    let rounded = (bounded / STEP_MS).round() * STEP_MS;
                    trim = if rounded == 0.0 { 0.0 } else { rounded };
                    format!("Recording Latency Trim → {trim:+.1} ms")
                }
            })
        }
        let Some(message) = message else {
            return Ok(None);
        };
        self.check_input(&request, recording)?;
        self.config
            .audio_input_device
            .clone_from(&request.input_device);
        self.config.audio_input_mode = request.mode;
        self.config.audio_input_monitor = request.monitor;
        self.config.audio_input_latency_ms = trim;
        self.policy.dirty = true;
        Ok(Some(InputUpdate {
            message,
            device_changed,
            reconfigure: reconfigure.then_some(request),
        }))
    }

    pub(crate) fn midi_input(&mut self, value: Option<String>) {
        self.config.midi_in_port = value;
    }
    pub(crate) fn midi_output(&mut self, value: Option<String>) {
        self.config.midi_out_port = value;
    }
    pub(crate) fn pad_mode(&mut self, value: MidiPadMode) {
        self.config.midi_pad_mode = value;
    }
    pub(crate) fn pickup(&mut self, value: bool) {
        self.config.midi_pickup = value;
    }
    /// A pending profile export belongs to one profile and set of learned mappings.
    pub(crate) fn midi_generation(&self) -> Generation {
        self.midi_generation.clone()
    }
    pub(crate) fn profile_path(&mut self, path: &Path) {
        self.midi_generation.invalidate();
        self.config.midi_profile_path = Some(path.to_owned());
    }
    pub(in crate::controller::hardware) fn builtin_profile(&mut self, profile: &MidiProfile) {
        self.midi_generation.invalidate();
        self.config.midi_profile_path = None;
        self.config.midi_profile.clone_from(&profile.id);
        self.config.midi_mappings.clear();
    }

    pub(in crate::controller::hardware) fn clear_mappings(&mut self) -> usize {
        let count = self.config.midi_mappings.len();
        if count > 0 {
            self.config.midi_mappings.clear();
            self.midi_generation.invalidate();
        }
        count
    }
    pub(crate) fn reset_mapping(&mut self, id: u64) {
        if let Some(mapping) = self.config.midi_mappings.iter_mut().find(|m| m.id == id) {
            self.midi_generation.invalidate();
            mapping.mode = MidiValueMode::Absolute;
            mapping.invert = false;
        }
    }
    pub(crate) fn remove_mapping(&mut self, id: u64) {
        self.retain_mappings(|m| m.id != id);
    }
    pub(crate) fn unlearn(&mut self, target: MidiTarget) -> bool {
        self.retain_mappings(|m| m.target != target)
    }
    fn retain_mappings(&mut self, keep: impl FnMut(&MidiMapping) -> bool) -> bool {
        let len = self.config.midi_mappings.len();
        self.config.midi_mappings.retain(keep);
        let changed = self.config.midi_mappings.len() != len;
        if changed {
            self.midi_generation.invalidate();
        }
        changed
    }

    pub(crate) fn invert_mapping(&mut self, mut mapping: MidiMapping, user: bool) -> Result<bool> {
        if user {
            let stored = self
                .config
                .midi_mappings
                .iter_mut()
                .find(|m| m.id == mapping.id)
                .context("No such MIDI mapping")?;
            stored.invert = !stored.invert;
            self.midi_generation.invalidate();
            return Ok(stored.invert);
        }
        mapping.invert = !mapping.invert;
        let invert = mapping.invert;
        mapping.id = self.next_mapping_id()?;
        self.replace_mapping(mapping)?;
        Ok(invert)
    }

    pub(crate) fn learn(
        &mut self,
        source: MidiSource,
        mode: MidiValueMode,
        target: MidiTarget,
    ) -> Result<String> {
        let mapping = MidiMapping::new(self.next_mapping_id()?, source, mode, target);
        let label = mapping.label.clone();
        self.replace_mapping(mapping)?;
        Ok(label)
    }

    fn next_mapping_id(&self) -> Result<u64> {
        const USER_MAPPING_BASE: u64 = 1000;
        self.config
            .midi_mappings
            .iter()
            .map(|m| m.id)
            .max()
            .unwrap_or(USER_MAPPING_BASE)
            .checked_add(1)
            .context("MIDI mapping identity space exhausted")
    }
    fn overlaps(a: &MidiMapping, b: &MidiMapping) -> bool {
        a.target == b.target || a.source.overlaps(b.source)
    }

    fn merged_mappings(
        &self,
        defaults: Vec<MidiMapping>,
    ) -> impl Iterator<Item = (MidiMapping, bool)> + '_ {
        let user = &self.config.midi_mappings;
        user.iter().cloned().map(|m| (m, true)).chain(
            defaults
                .into_iter()
                .filter(move |m| !user.iter().any(|other| Self::overlaps(other, m)))
                .map(|m| (m, false)),
        )
    }

    pub(crate) fn effective_mappings(&self, profile: MidiProfile) -> Vec<(MidiMapping, bool)> {
        self.merged_mappings(profile.mappings).collect()
    }

    pub(crate) fn profile_for_save(&self, mut profile: MidiProfile) -> MidiProfile {
        profile.mappings = self
            .merged_mappings(profile.mappings)
            .map(|(mapping, _)| mapping)
            .collect();
        profile
    }

    fn replace_mapping(&mut self, mapping: MidiMapping) -> Result<()> {
        let mut next = self.config.clone();
        next.midi_mappings.retain(|m| !Self::overlaps(m, &mapping));
        next.midi_mappings.push(mapping);
        next.validate()?;
        self.midi_generation.invalidate();
        self.config = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{App, MemoryHostIo, Project};
    use std::sync::Arc;

    #[test]
    fn invalid_latency_rejects_the_complete_input_change() {
        let io = Arc::new(MemoryHostIo::new("/virtual"));
        let mut app =
            App::new_with_host_io(Project::demo(), "input.json".into(), io.clone()).unwrap();
        app.apply_config(UserConfig::default()).unwrap();
        let before = app.config().clone();
        let result = app.hardware(crate::HardwareOp::ConfigureAudioInput {
            device: crate::AudioInputDeviceChoice::Named("Line in".into()),
            mode: Some(AudioInputMode::MonoRight),
            latency_ms: Some(f32::NAN),
            monitor: Some(InputMonitorMode::On),
        });
        assert!(result.is_err());
        assert_eq!(app.config(), &before);
        assert!(!app.config_dirty());
        assert!(io.saved_config().is_none());
    }

    #[test]
    fn failed_automatic_save_stays_dirty_until_a_valid_manual_save() {
        let io = MemoryHostIo::default();
        let mut settings = SavePolicy {
            automatic: true,
            dirty: false,
        };
        let invalid = UserConfig {
            default_preset: 0,
            ..UserConfig::default()
        };
        assert!(settings.persist(&io, &invalid).is_err());
        assert!(settings.dirty);
        assert!(settings.save(&io, &invalid).is_err());
        assert!(settings.dirty);
        settings.save(&io, &UserConfig::default()).unwrap();
        assert!(!settings.dirty);
        assert!(io.saved_config().is_some());
    }

    #[test]
    fn recent_projects_follow_host_paths_and_the_manual_save_policy() {
        let io = Arc::new(MemoryHostIo::new("/virtual"));
        let mut app =
            App::new_with_host_io(Project::demo(), "session.json".into(), io.clone()).unwrap();
        app.apply_config(UserConfig::default()).unwrap();
        app.set_config_persist_on_change(false);
        app.attach_session(
            "/virtual/takes".into(),
            Some(std::path::Path::new("songs/first.json")),
        )
        .unwrap();
        app.attach_session(
            "/virtual/takes".into(),
            Some(std::path::Path::new("second.json")),
        )
        .unwrap();
        app.attach_session(
            "/virtual/takes".into(),
            Some(std::path::Path::new("./songs/first.json")),
        )
        .unwrap();
        assert!(io.saved_config().is_none());
        assert!(app.config_dirty());
        assert_eq!(
            app.config().recent_projects,
            [
                PathBuf::from("/virtual/songs/first.json"),
                PathBuf::from("/virtual/second.json"),
            ]
        );
        app.studio(crate::StudioCommand::SaveConfig).unwrap();
        assert_eq!(
            io.saved_config().unwrap().recent_projects,
            app.config().recent_projects
        );
        app.set_config_persist_on_change(true);
        app.attach_session(
            "/virtual/takes".into(),
            Some(std::path::Path::new("third.json")),
        )
        .unwrap();
        assert_eq!(
            io.saved_config().unwrap().recent_projects[0],
            PathBuf::from("/virtual/third.json")
        );
        assert!(!app.config_dirty());
    }

    #[test]
    fn invalid_preferences_cannot_change_the_workspace_or_enable_persistence() {
        let io = Arc::new(MemoryHostIo::new("/virtual"));
        let mut app =
            App::new_with_host_io(Project::demo(), "session.json".into(), io.clone()).unwrap();
        app.set_config_persist_on_change(false);
        let original = app.config().clone();
        let visible = app.editor().workspace().monitor_visible();
        let invalid = UserConfig {
            ui_scale: f32::NAN,
            show_output_monitor: !visible,
            ..original.clone()
        };
        assert!(app.apply_config(invalid).is_err());
        assert_eq!(app.config(), &original);
        assert_eq!(app.editor().workspace().monitor_visible(), visible);
        app.attach_session(
            "/virtual/takes".into(),
            Some(std::path::Path::new("recovered.json")),
        )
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
        app.studio(crate::StudioCommand::OpenSettings).unwrap();
        app.press_key("r").unwrap();
        app.persist_window_state(1230, 812, false, false);
        assert!(app.config_dirty());
        assert!(io.saved_config().is_none());
        app.studio(crate::StudioCommand::SaveConfig).unwrap();
        assert!(!app.config_dirty());
        assert_eq!(io.saved_config().unwrap().window_width, Some(1230));
    }
}
