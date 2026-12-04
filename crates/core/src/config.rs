//! Persisted user preferences (`config.json`), loaded on startup and edited live
//! via Cadence's Settings Sheet (`g,`).

use crate::graph::{Project, ScaleSpec};
use crate::midi_map::{MidiMapping, MidiPadMode};
use crate::runtime::{
    AudioInputMode, AudioInputRequest, AudioStreamRequest, InputMonitorMode,
    MAX_AUDIO_BUFFER_FRAMES, MAX_AUDIO_LATENCY_TRIM_MS, MAX_AUDIO_SAMPLE_RATE,
    MIN_AUDIO_BUFFER_FRAMES, MIN_AUDIO_LATENCY_TRIM_MS, MIN_AUDIO_SAMPLE_RATE,
};
use crate::store::{read_bounded, write_atomic};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_CONFIG_BYTES: u64 = 256 * 1024;

pub const DEFAULT_WINDOW_WIDTH: u32 = 1440;
pub const DEFAULT_WINDOW_HEIGHT: u32 = 900;
pub const MIN_WINDOW_WIDTH: u32 = 800;
pub const MIN_WINDOW_HEIGHT: u32 = 520;
pub const MAX_WINDOW_WIDTH: u32 = 7680;
pub const MAX_WINDOW_HEIGHT: u32 = 4320;
pub const MIN_DEFAULT_BPM: f64 = 20.0;
pub const MAX_DEFAULT_BPM: f64 = 300.0;
pub const MIN_DEFAULT_ROOT_MIDI: u8 = 24;
pub const MAX_DEFAULT_ROOT_MIDI: u8 = 84;
pub const UI_SCALE_MIN: f32 = 0.85;
pub const UI_SCALE_DEFAULT: f32 = 1.0;
pub const UI_SCALE_MAX: f32 = 1.50;
pub const UI_SCALE_STEP: f32 = 0.05;

crate::define_choice_enum! {
    /// Semantic GPU theme identifier. Actual RGBA palettes live exclusively in `cadence-gui::theme`.
    #[derive(Default)]
    pub enum ThemeId {
        #[default]
        CadenceDark => ("cadence_dark", "Cadence Dark", ["dark"]),
        MidnightNeon => ("midnight_neon", "Midnight Neon", ["neon", "midnight"]),
        StudioLight => ("studio_light", "Studio Light", ["light"]),
    }
}

crate::define_choice_enum! {
    /// Preferred monospace UI typography family rendered by the GPU text pipeline.
    #[derive(Default)]
    pub enum FontFamily {
        #[default]
        IntelOneMono => ("intel_one_mono", "Intel One Mono", ["intel"]),
        JetBrainsMono => ("jetbrains_mono", "JetBrains Mono", ["jetbrains"]),
    }
}

crate::define_choice_enum! {
    /// Visibility policy for the compact stereo meter bar in the top chrome bar.
    #[derive(Default)]
    pub enum TopBarMeterMode {
        #[default]
        Auto => ("auto", "Auto (Output hidden)", []),
        Always => ("always", "Always", ["on"]),
        Off => ("off", "Off", ["none"]),
    }
}

/// Global user preferences persisted between sessions for the unified workspace.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserConfig {
    /// Active semantic GPU theme.
    pub theme: ThemeId,
    /// Preferred monospace UI typography family.
    #[serde(default)]
    pub font_family: FontFamily,
    /// Global UI typography and layout scale multiplier (`0.85..=1.50`).
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    /// Automatically follow the active section / playhead on startup.
    #[serde(default)]
    pub default_follow: bool,
    /// Automatically arm live take recording when playback starts (`t -> r` toggles live).
    #[serde(default)]
    pub auto_record_takes: bool,
    /// Show the Output oscilloscope/meter monitor by default.
    pub show_output_monitor: bool,
    /// Show the compact DSP CPU load pill in the top chrome bar.
    #[serde(default = "default_true")]
    pub show_top_bar_cpu: bool,
    /// Visibility policy for the compact stereo meter bar in the top chrome bar (`Auto`, `Always`, `Off`).
    #[serde(default)]
    pub top_bar_meter: TopBarMeterMode,
    /// Show contextual keyboard hints in the footer chrome bar.
    #[serde(default = "default_true")]
    pub show_key_hints: bool,
    /// Default tempo for newly created projects (`20.0..=300.0`).
    pub default_bpm: f64,
    /// Default musical key root MIDI note (`24..=84`, e.g. `62` = D4, `53` = F3).
    pub default_root_midi: u8,
    /// Default musical scale ID for newly created projects (`cadence_core::music::NAMED_SCALES`).
    #[serde(default = "default_scale")]
    pub default_scale: String,
    /// Preferred audio output device name (`None` = System Default, follows OS switches).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_output_device: Option<String>,
    /// Preferred audio input device name (`None` = inactive; no OS mic stream opened).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_input_device: Option<String>,
    /// Channel routing applied to hardware audio input frames (`Stereo`, `MonoLeft`, `MonoRight`).
    #[serde(default)]
    pub audio_input_mode: AudioInputMode,
    /// Software live input monitoring policy (`Off`, `Auto`, `On`).
    #[serde(default)]
    pub audio_input_monitor: InputMonitorMode,
    /// Manual audio recording latency trim in milliseconds (`-250.0..=250.0`) applied on top of
    /// hardware input + output buffer compensation.
    #[serde(default)]
    pub audio_input_latency_ms: f32,
    /// Preferred dedicated cue output device name (`None` = Off; reserved for cue bus).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_cue_device: Option<String>,
    /// Preferred audio output sample rate in Hz (`None` = Device Default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_sample_rate: Option<u32>,
    /// Preferred audio callback buffer size in frames (`None` = Auto safe default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_buffer_size: Option<u32>,
    /// Preferred MIDI input port name substring (auto-connected on startup if present).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_in_port: Option<String>,
    /// Preferred MIDI output port name substring for LED/OLED feedback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_out_port: Option<String>,
    /// Active built-in controller profile ID (`"generic"`, `"standard_cc"`, `"minilab3_daw"`).
    #[serde(default = "default_midi_profile")]
    pub midi_profile: String,
    /// Optional path to a custom `.midi.json` controller profile (overrides `midi_profile` when set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_profile_path: Option<PathBuf>,
    /// Enable soft-pickup takeover for absolute MIDI knobs/faders.
    #[serde(default = "default_true")]
    pub midi_pickup: bool,
    /// Default performance pad behavior (`notes`, `sections`, `mutes`).
    #[serde(default)]
    pub midi_pad_mode: MidiPadMode,
    /// User-learned MIDI controller mappings persisted globally across sessions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub midi_mappings: Vec<MidiMapping>,
    /// Most-recently-used project paths for the Project Open Sheet (`go`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_projects: Vec<PathBuf>,
    /// Additional user-configured sample search directories (scanned alongside defaults).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sample_dirs: Vec<String>,
    /// Additional user-configured external preset search directories (scanned alongside defaults).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preset_dirs: Vec<String>,
    /// Persisted non-maximized logical window width (`800..=7680`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_width: Option<u32>,
    /// Persisted non-maximized logical window height (`520..=4320`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_height: Option<u32>,
    /// Whether the GUI window was maximized when last closed.
    #[serde(default)]
    pub window_maximized: bool,
    /// Whether the GUI window was in native borderless fullscreen when last closed.
    #[serde(default)]
    pub window_fullscreen: bool,
}

fn default_midi_profile() -> String {
    "generic".into()
}

fn default_scale() -> String {
    "minor".into()
}

fn default_true() -> bool {
    true
}

fn default_ui_scale() -> f32 {
    UI_SCALE_DEFAULT
}

impl Default for UserConfig {
    fn default() -> Self {
        Self {
            theme: ThemeId::CadenceDark,
            font_family: FontFamily::IntelOneMono,
            ui_scale: UI_SCALE_DEFAULT,
            default_follow: false,
            auto_record_takes: false,
            show_output_monitor: true,
            show_top_bar_cpu: true,
            top_bar_meter: TopBarMeterMode::Auto,
            show_key_hints: true,
            default_bpm: 124.0,
            default_root_midi: 62,
            default_scale: default_scale(),
            audio_output_device: None,
            audio_input_device: None,
            audio_input_mode: AudioInputMode::Stereo,
            audio_input_monitor: InputMonitorMode::Off,
            audio_input_latency_ms: 0.0,
            audio_cue_device: None,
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
    /// Sanitize and clamp a UI scale factor into `[UI_SCALE_MIN, UI_SCALE_MAX]`,
    /// falling back to `UI_SCALE_DEFAULT` when non-finite.
    #[inline]
    pub fn clamp_ui_scale(scale: f32) -> f32 {
        if scale.is_finite() {
            scale.clamp(UI_SCALE_MIN, UI_SCALE_MAX)
        } else {
            UI_SCALE_DEFAULT
        }
    }

    /// Validated UI scale multiplier clamped to `[UI_SCALE_MIN, UI_SCALE_MAX]`.
    #[inline]
    pub fn clamped_ui_scale(&self) -> f32 {
        Self::clamp_ui_scale(self.ui_scale)
    }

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

    /// Resolve configured `default_root_midi` + `default_scale` into a [`ScaleSpec`].
    pub fn default_scale_spec(&self) -> ScaleSpec {
        let root = self
            .default_root_midi
            .clamp(MIN_DEFAULT_ROOT_MIDI, MAX_DEFAULT_ROOT_MIDI);
        ScaleSpec::from_named(root, &self.default_scale).unwrap_or_else(|| ScaleSpec::minor(root))
    }

    /// Construct a fresh [`Project`] initialized with user tempo and scale preferences.
    pub fn new_graph_project(&self, title: impl Into<String>) -> Project {
        let mut project = Project::new(title);
        project.meta.bpm = self.default_bpm.clamp(MIN_DEFAULT_BPM, MAX_DEFAULT_BPM);
        project.meta.scale = self.default_scale_spec();
        project
    }

    pub fn record_recent_project_canonical(&mut self, canonical: PathBuf) {
        self.recent_projects.retain(|p| p != &canonical);
        self.recent_projects.insert(0, canonical);
        self.recent_projects.truncate(12);
    }

    pub fn record_recent_project(&mut self, path: &Path) {
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.record_recent_project_canonical(canonical);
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
            self.default_bpm.is_finite()
                && (MIN_DEFAULT_BPM..=MAX_DEFAULT_BPM).contains(&self.default_bpm),
            "default_bpm must be {MIN_DEFAULT_BPM}..={MAX_DEFAULT_BPM}"
        );
        ensure!(
            (MIN_DEFAULT_ROOT_MIDI..=MAX_DEFAULT_ROOT_MIDI).contains(&self.default_root_midi),
            "default_root_midi must be {MIN_DEFAULT_ROOT_MIDI}..={MAX_DEFAULT_ROOT_MIDI}"
        );
        ensure!(
            crate::music::named_scale(&self.default_scale).is_some(),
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
        ensure!(
            self.midi_mappings.len() <= 512,
            "midi_mappings exceeds maximum of 512 bindings"
        );
        for mapping in &self.midi_mappings {
            mapping.validate()?;
        }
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
        Ok(())
    }

    /// Resolve the standard config path, honoring `CADENCE_CONFIG_PATH` for tests and custom setups.
    pub fn default_path() -> PathBuf {
        if let Ok(override_path) = std::env::var("CADENCE_CONFIG_PATH") {
            if !override_path.trim().is_empty() {
                return PathBuf::from(override_path);
            }
        }
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("cadence/config.json");
            }
        }
        if let Some(home) = crate::store::home_dir() {
            #[cfg(target_os = "macos")]
            {
                return home.join("Library/Application Support/cadence/config.json");
            }
            #[cfg(not(target_os = "macos"))]
            {
                return home.join(".config/cadence/config.json");
            }
        }
        PathBuf::from("cadence.config.json")
    }

    /// Parent directory of [`Self::default_path()`] (e.g. `~/.config/cadence` or
    /// `~/Library/Application Support/cadence`), used for user `presets/` discovery.
    pub fn default_config_dir() -> Option<PathBuf> {
        let path = Self::default_path();
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
    }

    /// Built-in factory/workspace `presets/` candidate directories (`./presets`,
    /// `$CADENCE_WORKSPACE_DIR/presets`, and `<exe_dir>/presets`), deduplicated.
    pub fn builtin_preset_roots() -> Vec<PathBuf> {
        let mut roots = Vec::with_capacity(3);
        let mut push_unique = |dir: PathBuf| {
            if !roots.contains(&dir) {
                roots.push(dir);
            }
        };
        push_unique(PathBuf::from("presets"));
        if let Some(ws) = option_env!("CADENCE_WORKSPACE_DIR").filter(|s| !s.is_empty()) {
            push_unique(Path::new(ws).join("presets"));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                push_unique(dir.join("presets"));
            }
        }
        roots
    }

    /// Standard preset search root order (highest priority first):
    /// `extra_dirs` -> project-adjacent `presets/` -> `self.preset_dirs` -> user config `presets/` ->
    /// [`Self::builtin_preset_roots()`] (`./presets`, `$CADENCE_WORKSPACE_DIR/presets`, `<exe_dir>/presets`).
    pub fn default_preset_roots(
        &self,
        extra_dirs: &[PathBuf],
        project_path: Option<&Path>,
    ) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        let mut push_unique = |dir: PathBuf| {
            if !roots.contains(&dir) {
                roots.push(dir);
            }
        };
        for dir in extra_dirs {
            push_unique(dir.clone());
        }
        if let Some(proj) = project_path {
            let base = if proj.is_dir() {
                Some(proj)
            } else {
                proj.parent()
            };
            if let Some(dir) = base {
                push_unique(dir.join("presets"));
            }
        }
        for dir in &self.preset_dirs {
            let trimmed = dir.trim();
            if !trimmed.is_empty() {
                push_unique(crate::store::expand_tilde(trimmed));
            }
        }
        if let Some(cfg_dir) = Self::default_config_dir() {
            push_unique(cfg_dir.join("presets"));
        }
        for builtin in Self::builtin_preset_roots() {
            push_unique(builtin);
        }
        roots
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        let bytes = read_bounded(path, MAX_CONFIG_BYTES)
            .with_context(|| format!("Reading config {}", path.display()))?;
        let cfg: Self = serde_json::from_slice(&bytes)
            .with_context(|| format!("Parsing config {}", path.display()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Load user config from `path`, falling back to `Self::default()` with a diagnostic
    /// warning when an existing file cannot be read, parsed, or validated (leaving disk untouched).
    pub fn load_from_diagnostic(path: &Path) -> UserConfigLoad {
        match std::fs::symlink_metadata(path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => UserConfigLoad {
                config: Self::default(),
                warning: None,
                corrupt_on_disk: false,
            },
            _ => match Self::load_from(path) {
                Ok(config) => UserConfigLoad {
                    config,
                    warning: None,
                    corrupt_on_disk: false,
                },
                Err(err) => UserConfigLoad {
                    config: Self::default(),
                    warning: Some(format!(
                        "Config {} could not be loaded ({err:#}); using defaults without overwriting file",
                        path.display()
                    )),
                    corrupt_on_disk: true,
                },
            },
        }
    }

    /// Load user config from `default_path()`, returning defaults plus diagnostics whenever
    /// an existing `config.json` fails to load so hosts never silently overwrite it.
    pub fn load_default_diagnostic() -> UserConfigLoad {
        Self::load_from_diagnostic(&Self::default_path())
    }

    /// Load user config from `default_path()`, falling back cleanly to `Self::default()` if absent.
    pub fn load_default() -> Self {
        Self::load_default_diagnostic().config
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        self.validate()?;
        let mut bytes = serde_json::to_vec_pretty(self).context("Serializing UserConfig")?;
        bytes.push(b'\n');
        write_atomic(path, MAX_CONFIG_BYTES, |buf| {
            buf.extend_from_slice(&bytes);
            Ok(())
        })?;
        Ok(())
    }

    pub fn save_default(&self) -> Result<PathBuf> {
        let path = Self::default_path();
        self.save_to(&path)?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{NodeId, ParamId, ParamTarget};
    use crate::midi_map::{MidiSource, MidiTarget, MidiValueMode};

    #[test]
    fn user_config_roundtrips_atomically_and_initializes_graph_project() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/config.json");
        let nid = NodeId::new(2).unwrap();
        let mut cfg = UserConfig {
            theme: ThemeId::MidnightNeon,
            font_family: FontFamily::IntelOneMono,
            ui_scale: 1.25,
            default_follow: true,
            auto_record_takes: true,
            show_output_monitor: false,
            show_top_bar_cpu: false,
            top_bar_meter: TopBarMeterMode::Always,
            show_key_hints: false,
            default_bpm: 128.0,
            default_root_midi: 53,
            default_scale: "dorian".into(),
            audio_output_device: Some("Studio DAC".into()),
            audio_input_device: Some("USB Preamp".into()),
            audio_input_mode: AudioInputMode::MonoLeft,
            audio_input_monitor: InputMonitorMode::Auto,
            audio_input_latency_ms: -4.5,
            audio_cue_device: Some("Headphones".into()),
            audio_sample_rate: Some(48_000),
            audio_buffer_size: Some(512),
            midi_in_port: Some("Minilab3 MIDI".into()),
            midi_out_port: Some("Minilab3 MIDI".into()),
            midi_profile: "minilab3_daw".into(),
            midi_profile_path: Some(PathBuf::from("/Users/studio/rig.midi.json")),
            midi_pickup: false,
            midi_pad_mode: MidiPadMode::Sections,
            midi_mappings: vec![MidiMapping::new(
                1,
                MidiSource::Cc {
                    channel: Some(0),
                    cc: 74,
                },
                MidiValueMode::Absolute,
                MidiTarget::param(ParamTarget::node(nid, ParamId::new(0))),
            )],
            recent_projects: Vec::new(),
            sample_dirs: vec!["~/Samples".into()],
            preset_dirs: vec!["~/Presets".into()],
            window_width: Some(1728),
            window_height: Some(1024),
            window_maximized: true,
            window_fullscreen: false,
        };
        cfg.record_recent_project(Path::new("examples/afterglow.json"));
        cfg.save_to(&path).unwrap();
        let loaded = UserConfig::load_from(&path).unwrap();
        assert_eq!(loaded, cfg);
        assert_eq!(loaded.window_dimensions(), (1728, 1024));

        let proj = loaded.new_graph_project("Session");
        proj.validate().unwrap();
        assert_eq!(proj.meta.bpm, 128.0);
        assert_eq!(proj.meta.scale.root_midi, 53);
        assert_eq!(proj.meta.scale.id(), "dorian");

        let minimal: UserConfig = serde_json::from_str("{}").unwrap();
        assert!(!minimal.auto_record_takes);
        assert_eq!(minimal.font_family, FontFamily::IntelOneMono);
        assert!((minimal.ui_scale - UI_SCALE_DEFAULT).abs() < 1e-6);
        assert_eq!(
            minimal.window_dimensions(),
            (DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT)
        );

        let huge = dir.path().join("oversized.json");
        std::fs::write(&huge, vec![b' '; (MAX_CONFIG_BYTES + 1) as usize]).unwrap();
        assert!(UserConfig::load_from(&huge).is_err());
    }

    #[test]
    fn diagnostic_config_loader_preserves_corrupt_file_and_reports_warning() {
        let dir = tempfile::tempdir().unwrap();

        let missing = dir.path().join("absent.json");
        let missing_load = UserConfig::load_from_diagnostic(&missing);
        assert_eq!(missing_load.config, UserConfig::default());
        assert!(missing_load.warning.is_none());
        assert!(!missing_load.corrupt_on_disk);

        let corrupt = dir.path().join("corrupt.json");
        let raw_corrupt = b"{ \"default_bpm\": 128, broken_json }";
        std::fs::write(&corrupt, raw_corrupt).unwrap();
        let corrupt_load = UserConfig::load_from_diagnostic(&corrupt);
        assert_eq!(corrupt_load.config, UserConfig::default());
        assert!(corrupt_load.corrupt_on_disk);
        let warning = corrupt_load
            .warning
            .as_deref()
            .expect("corrupt config must produce warning");
        assert!(warning.contains("could not be loaded"));
        assert!(warning.contains("without overwriting"));
        assert_eq!(std::fs::read(&corrupt).unwrap(), raw_corrupt);

        let invalid = dir.path().join("invalid.json");
        let raw_invalid = b"{\"default_bpm\": 9999.0}\n";
        std::fs::write(&invalid, raw_invalid).unwrap();
        let invalid_load = UserConfig::load_from_diagnostic(&invalid);
        assert_eq!(invalid_load.config, UserConfig::default());
        assert!(invalid_load.corrupt_on_disk);
        assert!(invalid_load.warning.is_some());
        assert_eq!(std::fs::read(&invalid).unwrap(), raw_invalid);
    }

    #[test]
    fn font_family_and_ui_scale_defaults_roundtrip_and_bounds() {
        assert_eq!(FontFamily::default(), FontFamily::IntelOneMono);
        assert_eq!(FontFamily::JetBrainsMono.slug(), "jetbrains_mono");
        assert_eq!(FontFamily::JetBrainsMono.label(), "JetBrains Mono");
        assert_eq!(FontFamily::IntelOneMono.slug(), "intel_one_mono");
        assert_eq!(FontFamily::IntelOneMono.label(), "Intel One Mono");
        assert_eq!(
            FontFamily::parse("jetbrains"),
            Some(FontFamily::JetBrainsMono)
        );
        assert_eq!(FontFamily::parse("intel"), Some(FontFamily::IntelOneMono));
        assert_eq!(
            FontFamily::parse("Intel One Mono"),
            Some(FontFamily::IntelOneMono)
        );
        assert_eq!(FontFamily::JetBrainsMono.cycle(1), FontFamily::IntelOneMono);
        assert_eq!(FontFamily::IntelOneMono.cycle(1), FontFamily::JetBrainsMono);

        let from_empty: UserConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(from_empty.font_family, FontFamily::IntelOneMono);
        assert!((from_empty.ui_scale - UI_SCALE_DEFAULT).abs() < 1e-6);
        from_empty.validate().unwrap();

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("typography.json");
        let cfg = UserConfig {
            font_family: FontFamily::JetBrainsMono,
            ui_scale: 1.35,
            ..UserConfig::default()
        };
        cfg.save_to(&path).unwrap();
        let reloaded = UserConfig::load_from(&path).unwrap();
        assert_eq!(reloaded.font_family, FontFamily::JetBrainsMono);
        assert!((reloaded.ui_scale - 1.35).abs() < 1e-6);

        // Out-of-range and non-finite `ui_scale` values fail `validate()` and clamp safely.
        assert!((UserConfig::clamp_ui_scale(0.20) - UI_SCALE_MIN).abs() < 1e-6);
        assert!((UserConfig::clamp_ui_scale(2.50) - UI_SCALE_MAX).abs() < 1e-6);
        assert!((UserConfig::clamp_ui_scale(f32::NAN) - UI_SCALE_DEFAULT).abs() < 1e-6);
        assert!((UserConfig::clamp_ui_scale(f32::INFINITY) - UI_SCALE_DEFAULT).abs() < 1e-6);

        for bad_scale in [0.50, 0.84, 1.51, 2.0, f32::NAN, f32::INFINITY] {
            let bad = UserConfig {
                ui_scale: bad_scale,
                ..UserConfig::default()
            };
            assert!(
                bad.validate().is_err(),
                "ui_scale {bad_scale} must be rejected by UserConfig::validate"
            );
            let clamped = bad.clamped_ui_scale();
            assert!((UI_SCALE_MIN..=UI_SCALE_MAX).contains(&clamped));
        }

        // Exact boundary values pass validation.
        for edge in [UI_SCALE_MIN, UI_SCALE_DEFAULT, UI_SCALE_MAX] {
            let ok = UserConfig {
                ui_scale: edge,
                ..UserConfig::default()
            };
            ok.validate().unwrap();
        }
    }
}
