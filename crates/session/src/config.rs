//! Persisted user preferences (`config.json`), loaded on startup and edited live
//! via Cadence's Settings modal (`g,` or `:settings`).
use cadence_playback::follow::FollowMode;
use cadence_model::midi_map::MidiMapping;
use cadence_playback::runtime::{
    AudioInputMode, AudioInputRequest, AudioStreamRequest, InputMonitorMode,
    MAX_AUDIO_BUFFER_FRAMES, MAX_AUDIO_LATENCY_TRIM_MS, MAX_AUDIO_SAMPLE_RATE,
    MIN_AUDIO_BUFFER_FRAMES, MIN_AUDIO_LATENCY_TRIM_MS, MIN_AUDIO_SAMPLE_RATE,
};
use anyhow::{ensure, Result};
use std::path::PathBuf;
use cadence_model::config::FontFamily;
use cadence_model::midi_map::MidiPadMode;
use cadence_model::config::ThemeId;
use cadence_model::config::TopBarMeterMode;

pub const DEFAULT_WINDOW_WIDTH: u32 = 1440;
pub const DEFAULT_WINDOW_HEIGHT: u32 = 900;
pub const MIN_WINDOW_WIDTH: u32 = 800;
pub const MIN_WINDOW_HEIGHT: u32 = 520;
pub const MAX_WINDOW_WIDTH: u32 = 7680;
pub const MAX_WINDOW_HEIGHT: u32 = 4320;
pub const MIN_DEFAULT_ROOT_MIDI: u8 = 24;
pub const MAX_DEFAULT_ROOT_MIDI: u8 = 84;
pub const UI_SCALE_MIN: f32 = 0.85;
pub const UI_SCALE_MAX: f32 = 1.50;
pub const UI_SCALE_DEFAULT: f32 = 1.0;

cadence_notation::define_choice_enum! {
    /// Embedded monospace font family rendered by the GPU Slug vector engine.
    #[derive(Default)]
    pub enum FontFamily {
        #[default]
        IntelOneMono => ("intel_one_mono", "Intel One Mono", ["intel", "one"]),
        JetBrainsMono => ("jetbrains_mono", "JetBrains Mono", ["jetbrains", "jb"]),
    }
}

cadence_notation::define_choice_enum! {
    /// Semantic GPU theme identifier. Actual RGBA palettes live exclusively in `cadence-gui::theme`.
    #[derive(Default)]
    pub enum ThemeId {
        #[default]
        CadenceDark => ("cadence_dark", "Cadence Dark", ["dark"]),
        MidnightNeon => ("midnight_neon", "Midnight Neon", ["neon", "midnight"]),
        StudioLight => ("studio_light", "Studio Light", ["light"]),
    }
}

cadence_notation::define_choice_enum! {
    /// Visibility policy for the compact stereo meter bar beside `FINAL` in the top chrome bar.
    #[derive(Default)]
    pub enum TopBarMeterMode {
        #[default]
        Auto => ("auto", "Auto (Output hidden)", []),
        Always => ("always", "Always", ["on"]),
        Off => ("off", "Off", ["none"]),
    }
}

/// Global user preferences persisted between sessions.
#[derive(Clone, Debug, PartialEq)]
pub struct UserConfig {
    /// Active semantic GPU theme.
    pub theme: ThemeId,
    /// Active embedded monospace font family (`Intel One Mono` default, `JetBrains Mono`).
    pub font_family: FontFamily,
    /// Continuous logical UI typography and chrome scale factor (`0.85..=1.50`).
    pub ui_scale: f32,
    /// Startup deck layout preset (`1` Compose, `2` Sound Design, `3` Mix, `4` Song Map).
    pub default_preset: u8,
    /// Default viewport follow behavior on startup.
    pub default_follow: FollowMode,
    /// Automatically arm live take recording when playback starts (`tr` toggles live).
    pub auto_record_takes: bool,
    /// Show the Final Output oscilloscope/meter strip by default.
    pub show_output_monitor: bool,
    /// Visibility policy for the compact stereo meter bar beside `FINAL` (`Auto`, `Always`, `Off`).
    pub top_bar_meter: TopBarMeterMode,
    /// Show compact vertical stereo level meter pills inside Arrange lane gutters.
    pub show_arrange_lane_meters: bool,
    /// Default tempo for newly created (`--empty` / `:new`) projects (`20.0..=300.0`).
    pub default_bpm: f64,
    /// Default musical key root MIDI note (`24..=84`, e.g. `62` = D4, `53` = F3).
    pub default_root_midi: u8,
    /// Default musical scale ID for newly created projects (`cadence_core::music::NAMED_SCALES`).
    pub default_scale: String,
    /// Preferred audio output device name (`None` = System Default, follows OS switches).
    pub audio_output_device: Option<String>,
    /// Preferred audio input device name (`None` = inactive; no OS mic stream opened).
    pub audio_input_device: Option<String>,
    /// Channel routing applied to hardware audio input frames (`Stereo`, `MonoLeft`, `MonoRight`).
    pub audio_input_mode: AudioInputMode,
    /// Software live input monitoring policy (`Off`, `Auto`, `On`).
    pub audio_input_monitor: InputMonitorMode,
    /// Manual audio recording latency trim in milliseconds (`-250.0..=250.0`) applied on top of
    /// hardware input + output buffer compensation.
    pub audio_input_latency_ms: f32,
    /// Preferred audio output sample rate in Hz (`None` = Device Default).
    pub audio_sample_rate: Option<u32>,
    /// Preferred audio callback buffer size in frames (`None` = Auto safe default).
    pub audio_buffer_size: Option<u32>,
    /// Preferred MIDI input port name substring (auto-connected on startup if present).
    pub midi_in_port: Option<String>,
    /// Preferred MIDI output port name substring for LED/OLED feedback.
    pub midi_out_port: Option<String>,
    /// Active built-in controller profile ID (`"generic"`, `"standard_cc"`, `"minilab3_daw"`).
    pub midi_profile: String,
    /// Optional path to a custom `.midi.json` controller profile (overrides `midi_profile` when set).
    pub midi_profile_path: Option<PathBuf>,
    /// Enable soft-pickup takeover for absolute MIDI knobs/faders.
    pub midi_pickup: bool,
    /// Default performance pad behavior (`notes`, `sections`, `mutes`).
    pub midi_pad_mode: MidiPadMode,
    /// User-learned MIDI controller mappings persisted globally across sessions.
    pub midi_mappings: Vec<MidiMapping>,
    /// Most-recently-used project & `.rbs` paths for the File Hub.
    pub recent_projects: Vec<PathBuf>,
    /// Additional user-configured sample search directories (scanned alongside defaults).
    pub sample_dirs: Vec<String>,
    /// Additional user-configured external preset search directories (scanned alongside defaults).
    pub preset_dirs: Vec<String>,
    /// Persisted non-maximized logical window width (`800..=7680`).
    pub window_width: Option<u32>,
    /// Persisted non-maximized logical window height (`520..=4320`).
    pub window_height: Option<u32>,
    /// Whether the GUI window was maximized when last closed.
    pub window_maximized: bool,
    /// Whether the GUI window was in native borderless fullscreen when last closed.
    pub window_fullscreen: bool,
}

fn default_midi_profile() -> String {
    "generic".into()
}

fn default_scale() -> String {
    "minor".into()
}

impl Default for UserConfig {
    fn default() -> Self {
        Self {
            theme: ThemeId::CadenceDark,
            font_family: FontFamily::default(),
            ui_scale: UI_SCALE_DEFAULT,
            default_preset: 1,
            default_follow: FollowMode::Off,
            auto_record_takes: false,
            show_output_monitor: true,
            top_bar_meter: TopBarMeterMode::Auto,
            show_arrange_lane_meters: false,
            default_bpm: 124.0,
            default_root_midi: 62,
            default_scale: default_scale(),
            audio_output_device: None,
            audio_input_device: None,
            audio_input_mode: AudioInputMode::Stereo,
            audio_input_monitor: InputMonitorMode::Off,
            audio_input_latency_ms: 0.0,
            audio_sample_rate: None,
            audio_buffer_size: None,
            midi_in_port: None,
            midi_out_port: None,
            midi_profile: default_midi_profile(),
            midi_profile_path: None,
            midi_pickup: true,
            midi_pad_mode: MidiPadMode::Notes,
            midi_mappings: Vec::new(),
            recent_projects: Vec::new(),
            sample_dirs: Vec::new(),
            preset_dirs: Vec::new(),
            window_width: None,
            window_height: None,
            window_maximized: false,
            window_fullscreen: false,
        }
    }
}

/// Result of loading persisted [`UserConfig`] with non-fatal diagnostics.
#[derive(Clone, Debug, PartialEq)]
pub struct UserConfigLoad {
    pub config: UserConfig,
    /// Human-readable warning when an existing config file could not be read, parsed, or validated.
    pub warning: Option<String>,
    /// True when a file exists at the config path but failed to load.
    /// Hosts must skip automatic saves so the user's file is never silently overwritten.
    pub corrupt_on_disk: bool,
}

impl UserConfig {
    /// Clamped logical window dimensions for restoring the non-maximized GUI frame.
    pub fn window_dimensions(&self) -> (u32, u32) {
        (
            self.window_width
                .unwrap_or(DEFAULT_WINDOW_WIDTH)
                .clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH),
            self.window_height
                .unwrap_or(DEFAULT_WINDOW_HEIGHT)
                .clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT),
        )
    }

    pub fn record_recent_project_canonical(&mut self, canonical: PathBuf) {
        self.recent_projects.retain(|p| p != &canonical);
        self.recent_projects.insert(0, canonical);
        self.recent_projects.truncate(12);
    }

    /// Build an [`AudioStreamRequest`] from the persisted audio device preferences.
    pub fn audio_stream_request(&self) -> AudioStreamRequest {
        AudioStreamRequest {
            output_device: self.audio_output_device.clone(),
            sample_rate: self.audio_sample_rate,
            buffer_frames: self.audio_buffer_size,
        }
    }

    /// Build an [`AudioInputRequest`] from the persisted audio input & monitoring preferences.
    pub fn audio_input_request(&self) -> AudioInputRequest {
        AudioInputRequest {
            input_device: self.audio_input_device.clone(),
            mode: self.audio_input_mode,
            monitor: self.audio_input_monitor,
        }
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.ui_scale.is_finite() && (UI_SCALE_MIN..=UI_SCALE_MAX).contains(&self.ui_scale),
            "ui_scale must be {UI_SCALE_MIN}..={UI_SCALE_MAX}"
        );
        ensure!(
            (1..=4).contains(&self.default_preset),
            "default_preset must be 1..=4"
        );
        ensure!(
            self.default_bpm.is_finite()
                && (cadence_dsp::math::MIN_TEMPO_BPM..=cadence_dsp::math::MAX_TEMPO_BPM)
                    .contains(&self.default_bpm),
            "default_bpm must be {}..={}",
            cadence_dsp::math::MIN_TEMPO_BPM,
            cadence_dsp::math::MAX_TEMPO_BPM
        );
        ensure!(
            (MIN_DEFAULT_ROOT_MIDI..=MAX_DEFAULT_ROOT_MIDI).contains(&self.default_root_midi),
            "default_root_midi must be {MIN_DEFAULT_ROOT_MIDI}..={MAX_DEFAULT_ROOT_MIDI}"
        );
        ensure!(
            cadence_music::scale::named_scale(&self.default_scale).is_some(),
            "default_scale '{}' is not a known scale",
            self.default_scale
        );
        if let Some(sr) = self.audio_sample_rate {
            ensure!(
                (MIN_AUDIO_SAMPLE_RATE..=MAX_AUDIO_SAMPLE_RATE).contains(&sr),
                "audio_sample_rate must be {MIN_AUDIO_SAMPLE_RATE}..={MAX_AUDIO_SAMPLE_RATE}"
            );
        }
        if let Some(buf) = self.audio_buffer_size {
            ensure!(
                (MIN_AUDIO_BUFFER_FRAMES..=MAX_AUDIO_BUFFER_FRAMES).contains(&buf),
                "audio_buffer_size must be {MIN_AUDIO_BUFFER_FRAMES}..={MAX_AUDIO_BUFFER_FRAMES}"
            );
        }
        ensure!(
            self.audio_input_latency_ms.is_finite()
                && (MIN_AUDIO_LATENCY_TRIM_MS..=MAX_AUDIO_LATENCY_TRIM_MS)
                    .contains(&self.audio_input_latency_ms),
            "audio_input_latency_ms must be {MIN_AUDIO_LATENCY_TRIM_MS}..={MAX_AUDIO_LATENCY_TRIM_MS}"
        );
        if let Some(w) = self.window_width {
            ensure!(
                (MIN_WINDOW_WIDTH..=MAX_WINDOW_WIDTH).contains(&w),
                "window_width must be {MIN_WINDOW_WIDTH}..={MAX_WINDOW_WIDTH}"
            );
        }
        if let Some(h) = self.window_height {
            ensure!(
                (MIN_WINDOW_HEIGHT..=MAX_WINDOW_HEIGHT).contains(&h),
                "window_height must be {MIN_WINDOW_HEIGHT}..={MAX_WINDOW_HEIGHT}"
            );
        }
        ensure!(
            self.midi_mappings.len() <= 256,
            "At most 256 persisted MIDI mappings are supported"
        );
        let mut mapping_ids = std::collections::HashSet::with_capacity(self.midi_mappings.len());
        for mapping in &self.midi_mappings {
            mapping.validate()?;
            ensure!(
                mapping_ids.insert(mapping.id),
                "Duplicate persisted MIDI mapping ID {}",
                mapping.id
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_config_defaults_validate_and_clamp_window_dimensions() {
        let cfg = UserConfig::default();
        cfg.validate().unwrap();
        assert_eq!(
            cfg.window_dimensions(),
            (DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT)
        );
        let invalid = UserConfig {
            default_bpm: 9999.0,
            ..UserConfig::default()
        };
        assert!(invalid.validate().is_err());
    }
}

// From `Project::empty_with_config`; to become `UserConfig::new_project`.
    /// Empty project pre-populated with user preferences (`default_bpm`, `default_root_midi`, `default_scale`).
    pub fn empty_with_config(config: &crate::config::UserConfig) -> Self {
        let mut project = Self::empty();
        if config.default_bpm.is_finite() {
            project.bpm = cadence_music::tempo::Bpm::clamped(config.default_bpm);
        }
        project.root_midi = config
            .default_root_midi
            .clamp(MIN_DEFAULT_ROOT_MIDI, MAX_DEFAULT_ROOT_MIDI);
        if let Some(scale) = cadence_music::scale::named_scale(&config.default_scale) {
            project.scale = scale;
        }
        project
    }

