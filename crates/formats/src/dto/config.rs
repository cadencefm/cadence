//! Strict on-disk `serde` DTOs for `UserConfig`, `MidiProfile`, and `FilterGrooveFile`.

use super::{ChoiceDto, ParamRefDto};
use cadence_core::config::{
    FontFamily, ThemeId, TopBarMeterMode, UserConfig, DEFAULT_EXPORT_SAMPLE_RATE, UI_SCALE_DEFAULT,
};
use cadence_core::filter_patterns::FilterEnvPreset;
use cadence_core::follow::FollowMode;
use cadence_core::midi_map::{
    FeedbackProtocol, MidiMapping, MidiPadMode, MidiProfile, MidiSource, MidiTarget,
    MidiTransportAction, MidiValueMode, DEFAULT_PAD_NOTES,
};
use cadence_core::runtime::{AudioInputMode, InputMonitorMode};
use cadence_core::wav::WavDepth;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

fn default_one() -> f32 {
    1.0
}

fn default_export_sample_rate() -> u32 {
    DEFAULT_EXPORT_SAMPLE_RATE
}

fn default_true() -> bool {
    true
}

fn default_pad_notes() -> [u8; 8] {
    DEFAULT_PAD_NOTES
}

fn default_midi_profile() -> String {
    MidiProfile::GENERIC_ID.into()
}

fn default_scale() -> String {
    "minor".into()
}

fn default_ui_scale() -> f32 {
    UI_SCALE_DEFAULT
}

// ─── MIDI Controller Mapping & Profile DTOs ─────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MidiSourceDto {
    Cc {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<u8>,
        cc: u8,
    },
    Note {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<u8>,
        note: u8,
    },
    PitchBend {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<u8>,
    },
}

impl From<MidiSource> for MidiSourceDto {
    fn from(s: MidiSource) -> Self {
        match s {
            MidiSource::Cc { channel, cc } => Self::Cc { channel, cc },
            MidiSource::Note { channel, note } => Self::Note { channel, note },
            MidiSource::PitchBend { channel } => Self::PitchBend { channel },
        }
    }
}

impl From<MidiSourceDto> for MidiSource {
    fn from(dto: MidiSourceDto) -> Self {
        match dto {
            MidiSourceDto::Cc { channel, cc } => Self::Cc { channel, cc },
            MidiSourceDto::Note { channel, note } => Self::Note { channel, note },
            MidiSourceDto::PitchBend { channel } => Self::PitchBend { channel },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MidiTransportActionDto {
    PlayPause,
    Stop,
    PauseAndFade,
    Record,
    LoopToggle,
    TapTempo,
    PrevSection,
    NextSection,
    NavigateControl,
    ConfirmControl,
    KeepLive,
}

impl From<MidiTransportAction> for MidiTransportActionDto {
    fn from(a: MidiTransportAction) -> Self {
        match a {
            MidiTransportAction::PlayPause => Self::PlayPause,
            MidiTransportAction::Stop => Self::Stop,
            MidiTransportAction::PauseAndFade => Self::PauseAndFade,
            MidiTransportAction::Record => Self::Record,
            MidiTransportAction::LoopToggle => Self::LoopToggle,
            MidiTransportAction::TapTempo => Self::TapTempo,
            MidiTransportAction::PrevSection => Self::PrevSection,
            MidiTransportAction::NextSection => Self::NextSection,
            MidiTransportAction::NavigateControl => Self::NavigateControl,
            MidiTransportAction::ConfirmControl => Self::ConfirmControl,
            MidiTransportAction::KeepLive => Self::KeepLive,
        }
    }
}

impl From<MidiTransportActionDto> for MidiTransportAction {
    fn from(dto: MidiTransportActionDto) -> Self {
        match dto {
            MidiTransportActionDto::PlayPause => Self::PlayPause,
            MidiTransportActionDto::Stop => Self::Stop,
            MidiTransportActionDto::PauseAndFade => Self::PauseAndFade,
            MidiTransportActionDto::Record => Self::Record,
            MidiTransportActionDto::LoopToggle => Self::LoopToggle,
            MidiTransportActionDto::TapTempo => Self::TapTempo,
            MidiTransportActionDto::PrevSection => Self::PrevSection,
            MidiTransportActionDto::NextSection => Self::NextSection,
            MidiTransportActionDto::NavigateControl => Self::NavigateControl,
            MidiTransportActionDto::ConfirmControl => Self::ConfirmControl,
            MidiTransportActionDto::KeepLive => Self::KeepLive,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MidiTargetDto {
    Param {
        address: ParamRefDto,
    },
    FocusedMacro {
        slot: usize,
    },
    ProjectMacro {
        slot: usize,
    },
    LaneGain {
        lane_index: usize,
    },
    Transport {
        action: MidiTransportActionDto,
    },
    LaunchSection {
        index: usize,
    },
    LaunchLaneSlot {
        lane_index: usize,
        slot_index: usize,
    },
    MuteLane {
        lane_index: usize,
    },
    SoloLane {
        lane_index: usize,
    },
}

impl From<MidiTarget> for MidiTargetDto {
    fn from(t: MidiTarget) -> Self {
        match t {
            MidiTarget::Param { address } => Self::Param {
                address: address.into(),
            },
            MidiTarget::FocusedMacro { slot } => Self::FocusedMacro { slot },
            MidiTarget::ProjectMacro { slot } => Self::ProjectMacro { slot },
            MidiTarget::LaneGain { lane_index } => Self::LaneGain { lane_index },
            MidiTarget::Transport { action } => Self::Transport {
                action: action.into(),
            },
            MidiTarget::LaunchSection { index } => Self::LaunchSection { index },
            MidiTarget::LaunchLaneSlot {
                lane_index,
                slot_index,
            } => Self::LaunchLaneSlot {
                lane_index,
                slot_index,
            },
            MidiTarget::MuteLane { lane_index } => Self::MuteLane { lane_index },
            MidiTarget::SoloLane { lane_index } => Self::SoloLane { lane_index },
        }
    }
}

impl From<MidiTargetDto> for MidiTarget {
    fn from(dto: MidiTargetDto) -> Self {
        match dto {
            MidiTargetDto::Param { address } => Self::Param {
                address: address.into(),
            },
            MidiTargetDto::FocusedMacro { slot } => Self::FocusedMacro { slot },
            MidiTargetDto::ProjectMacro { slot } => Self::ProjectMacro { slot },
            MidiTargetDto::LaneGain { lane_index } => Self::LaneGain { lane_index },
            MidiTargetDto::Transport { action } => Self::Transport {
                action: action.into(),
            },
            MidiTargetDto::LaunchSection { index } => Self::LaunchSection { index },
            MidiTargetDto::LaunchLaneSlot {
                lane_index,
                slot_index,
            } => Self::LaunchLaneSlot {
                lane_index,
                slot_index,
            },
            MidiTargetDto::MuteLane { lane_index } => Self::MuteLane { lane_index },
            MidiTargetDto::SoloLane { lane_index } => Self::SoloLane { lane_index },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MidiMappingDto {
    /// Settings number their learned mappings. A profile counts its own instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    /// Named after its target when left out.
    #[serde(default)]
    pub label: Option<String>,
    pub source: MidiSourceDto,
    #[serde(default)]
    pub mode: ChoiceDto<MidiValueMode>,
    pub target: MidiTargetDto,
    #[serde(default)]
    pub min: f32,
    #[serde(default = "default_one")]
    pub max: f32,
    #[serde(default)]
    pub invert: bool,
    #[serde(default = "default_true")]
    pub pickup: bool,
}

impl From<&MidiMapping> for MidiMappingDto {
    fn from(m: &MidiMapping) -> Self {
        Self {
            id: Some(m.id),
            label: Some(m.label.clone()),
            source: m.source.into(),
            mode: m.mode.into(),
            target: m.target.into(),
            min: m.min,
            max: m.max,
            invert: m.invert,
            pickup: m.pickup,
        }
    }
}

impl From<MidiMappingDto> for MidiMapping {
    fn from(dto: MidiMappingDto) -> Self {
        let target = MidiTarget::from(dto.target);
        Self {
            id: dto.id.unwrap_or_default(),
            label: dto.label.unwrap_or_else(|| target.default_label()),
            source: dto.source.into(),
            mode: dto.mode.into_inner(),
            target,
            min: dto.min,
            max: dto.max,
            invert: dto.invert,
            pickup: dto.pickup,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackProtocolDto {
    #[default]
    None,
    StandardCcNote,
    ArturiaDaw,
}

impl From<FeedbackProtocol> for FeedbackProtocolDto {
    fn from(f: FeedbackProtocol) -> Self {
        match f {
            FeedbackProtocol::None => Self::None,
            FeedbackProtocol::StandardCcNote => Self::StandardCcNote,
            FeedbackProtocol::ArturiaDaw => Self::ArturiaDaw,
        }
    }
}

impl From<FeedbackProtocolDto> for FeedbackProtocol {
    fn from(dto: FeedbackProtocolDto) -> Self {
        match dto {
            FeedbackProtocolDto::None => Self::None,
            FeedbackProtocolDto::StandardCcNote => Self::StandardCcNote,
            FeedbackProtocolDto::ArturiaDaw => Self::ArturiaDaw,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MidiProfileDto {
    pub name: String,
    #[serde(default)]
    pub feedback: FeedbackProtocolDto,
    #[serde(default)]
    pub pad_channel: Option<u8>,
    #[serde(default = "default_pad_notes")]
    pub pad_notes: [u8; 8],
    #[serde(default)]
    pub mappings: Vec<MidiMappingDto>,
}

impl From<&MidiProfile> for MidiProfileDto {
    fn from(p: &MidiProfile) -> Self {
        Self {
            name: p.name.clone(),
            feedback: p.feedback.into(),
            pad_channel: p.pad_channel,
            pad_notes: p.pad_notes,
            mappings: p
                .mappings
                .iter()
                .map(|m| MidiMappingDto {
                    id: None,
                    ..m.into()
                })
                .collect(),
        }
    }
}

impl MidiProfileDto {
    /// The file's name supplies the profile's `id`.
    pub fn into_profile(self, id: String) -> MidiProfile {
        let mut profile = MidiProfile {
            id,
            name: self.name,
            feedback: self.feedback.into(),
            pad_channel: self.pad_channel,
            pad_notes: self.pad_notes,
            mappings: Vec::new(),
        };
        profile.set_mappings(self.mappings.into_iter().map(Into::into));
        profile
    }
}

// ─── Persisted UserConfig DTO ───────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserConfigDto {
    pub theme: ChoiceDto<ThemeId>,
    #[serde(default)]
    pub font_family: ChoiceDto<FontFamily>,
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    pub default_preset: u8,
    pub default_follow: ChoiceDto<FollowMode>,
    #[serde(default)]
    pub auto_record_takes: bool,
    pub show_output_monitor: bool,
    #[serde(default)]
    pub top_bar_meter: ChoiceDto<TopBarMeterMode>,
    #[serde(default)]
    pub show_arrange_lane_meters: bool,
    pub default_bpm: f64,
    pub default_root_midi: u8,
    #[serde(default = "default_scale")]
    pub default_scale: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_output_device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_input_device: Option<String>,
    #[serde(default)]
    pub audio_input_mode: ChoiceDto<AudioInputMode>,
    #[serde(default)]
    pub audio_input_monitor: ChoiceDto<InputMonitorMode>,
    #[serde(default)]
    pub audio_input_latency_ms: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_buffer_size: Option<u32>,
    #[serde(default)]
    pub export_depth: ChoiceDto<WavDepth>,
    #[serde(default = "default_true")]
    pub export_dither: bool,
    #[serde(default = "default_export_sample_rate")]
    pub export_sample_rate: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_in_port: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_out_port: Option<String>,
    #[serde(default = "default_midi_profile")]
    pub midi_profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_profile_path: Option<PathBuf>,
    #[serde(default = "default_true")]
    pub midi_pickup: bool,
    #[serde(default)]
    pub midi_pad_mode: ChoiceDto<MidiPadMode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub midi_mappings: Vec<MidiMappingDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_projects: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sample_dirs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preset_dirs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_height: Option<u32>,
    #[serde(default)]
    pub window_maximized: bool,
    #[serde(default)]
    pub window_fullscreen: bool,
}

impl Default for UserConfigDto {
    fn default() -> Self {
        Self::from(&UserConfig::default())
    }
}

impl From<&UserConfig> for UserConfigDto {
    fn from(c: &UserConfig) -> Self {
        Self {
            theme: c.theme.into(),
            font_family: c.font_family.into(),
            ui_scale: c.ui_scale,
            default_preset: c.default_preset,
            default_follow: c.default_follow.into(),
            auto_record_takes: c.auto_record_takes,
            show_output_monitor: c.show_output_monitor,
            top_bar_meter: c.top_bar_meter.into(),
            show_arrange_lane_meters: c.show_arrange_lane_meters,
            default_bpm: c.default_bpm,
            default_root_midi: c.default_root_midi,
            default_scale: c.default_scale.clone(),
            audio_output_device: c.audio_output_device.clone(),
            audio_input_device: c.audio_input_device.clone(),
            audio_input_mode: c.audio_input_mode.into(),
            audio_input_monitor: c.audio_input_monitor.into(),
            audio_input_latency_ms: c.audio_input_latency_ms,
            audio_sample_rate: c.audio_sample_rate,
            audio_buffer_size: c.audio_buffer_size,
            export_depth: c.export_depth.into(),
            export_dither: c.export_dither,
            export_sample_rate: c.export_sample_rate,
            midi_in_port: c.midi_in_port.clone(),
            midi_out_port: c.midi_out_port.clone(),
            midi_profile: c.midi_profile.clone(),
            midi_profile_path: c.midi_profile_path.clone(),
            midi_pickup: c.midi_pickup,
            midi_pad_mode: c.midi_pad_mode.into(),
            midi_mappings: c.midi_mappings.iter().map(Into::into).collect(),
            recent_projects: c.recent_projects.clone(),
            sample_dirs: c.sample_dirs.clone(),
            preset_dirs: c.preset_dirs.clone(),
            window_width: c.window_width,
            window_height: c.window_height,
            window_maximized: c.window_maximized,
            window_fullscreen: c.window_fullscreen,
        }
    }
}

impl From<UserConfigDto> for UserConfig {
    fn from(dto: UserConfigDto) -> Self {
        Self {
            theme: dto.theme.into_inner(),
            font_family: dto.font_family.into_inner(),
            ui_scale: dto.ui_scale,
            default_preset: dto.default_preset,
            default_follow: dto.default_follow.into_inner(),
            auto_record_takes: dto.auto_record_takes,
            show_output_monitor: dto.show_output_monitor,
            top_bar_meter: dto.top_bar_meter.into_inner(),
            show_arrange_lane_meters: dto.show_arrange_lane_meters,
            default_bpm: dto.default_bpm,
            default_root_midi: dto.default_root_midi,
            default_scale: dto.default_scale,
            audio_output_device: dto.audio_output_device,
            audio_input_device: dto.audio_input_device,
            audio_input_mode: dto.audio_input_mode.into_inner(),
            audio_input_monitor: dto.audio_input_monitor.into_inner(),
            audio_input_latency_ms: dto.audio_input_latency_ms,
            audio_sample_rate: dto.audio_sample_rate,
            audio_buffer_size: dto.audio_buffer_size,
            export_depth: dto.export_depth.into_inner(),
            export_dither: dto.export_dither,
            export_sample_rate: dto.export_sample_rate,
            midi_in_port: dto.midi_in_port,
            midi_out_port: dto.midi_out_port,
            midi_profile: dto.midi_profile,
            midi_profile_path: dto.midi_profile_path,
            midi_pickup: dto.midi_pickup,
            midi_pad_mode: dto.midi_pad_mode.into_inner(),
            midi_mappings: dto.midi_mappings.into_iter().map(Into::into).collect(),
            recent_projects: dto.recent_projects,
            sample_dirs: dto.sample_dirs,
            preset_dirs: dto.preset_dirs,
            window_width: dto.window_width,
            window_height: dto.window_height,
            window_maximized: dto.window_maximized,
            window_fullscreen: dto.window_fullscreen,
        }
    }
}

// ─── External Rhythmic Filter Groove Bank DTOs ──────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilterEnvPresetDto {
    pub id: u8,
    pub name: String,
    pub category: String,
    pub resolution: u8,
    pub length: u8,
    pub smooth_attack: bool,
    pub steps: Vec<u8>,
}

impl From<&FilterEnvPreset> for FilterEnvPresetDto {
    fn from(p: &FilterEnvPreset) -> Self {
        Self {
            id: p.id,
            name: p.name.clone(),
            category: p.category.clone(),
            resolution: p.resolution,
            length: p.length,
            smooth_attack: p.smooth_attack,
            steps: p.steps.clone(),
        }
    }
}

impl From<FilterEnvPresetDto> for FilterEnvPreset {
    fn from(dto: FilterEnvPresetDto) -> Self {
        Self {
            id: dto.id,
            name: dto.name,
            category: dto.category,
            resolution: dto.resolution,
            length: dto.length,
            smooth_attack: dto.smooth_attack,
            steps: dto.steps,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilterGrooveFileDto {
    pub version: u32,
    pub grooves: Vec<FilterEnvPresetDto>,
}
