//! Audio devices as the control side sees them: what is asked of a stream, what it reports, and what is available.

/// Supported audio device sample-rate range (`Hz`).
pub const MIN_AUDIO_SAMPLE_RATE: u32 = 8_000;
pub const MAX_AUDIO_SAMPLE_RATE: u32 = 384_000;
/// Supported explicit audio callback buffer size range (`frames`).
pub const MIN_AUDIO_BUFFER_FRAMES: u32 = 32;
pub const MAX_AUDIO_BUFFER_FRAMES: u32 = 8_192;
/// Standard discrete sample rates presented in the Devices · Audio UI.
pub const STANDARD_SAMPLE_RATES: &[u32] = &[44_100, 48_000, 88_200, 96_000, 176_400, 192_000];
/// Standard discrete buffer frame sizes presented in the Devices · Audio UI.
pub const STANDARD_BUFFER_SIZES: &[u32] = &[64, 128, 256, 512, 1024, 2048];
/// Manual audio recording latency compensation trim bounds in milliseconds.
pub const MIN_AUDIO_LATENCY_TRIM_MS: f32 = -250.0;
pub const MAX_AUDIO_LATENCY_TRIM_MS: f32 = 250.0;

cadence_notation::define_choice_enum! {
    /// Channel routing applied to hardware audio input frames before metering and capture.
    #[derive(Default)]
    pub enum AudioInputMode [array] {
        #[default]
        Stereo => ("stereo", "Stereo (1+2)", ["1+2", "1-2", "st"]),
        MonoLeft => ("mono_left", "Mono (Ch 1)", ["mono", "left", "ch1", "1", "l"]),
        MonoRight => ("mono_right", "Mono (Ch 2)", ["right", "ch2", "2", "r"]),
    }
}

impl AudioInputMode {
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Stereo => 0,
            Self::MonoLeft => 1,
            Self::MonoRight => 2,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::MonoLeft,
            2 => Self::MonoRight,
            _ => Self::Stereo,
        }
    }
}

cadence_notation::define_choice_enum! {
    /// Software live input monitoring policy (defaults to `Off` to prevent feedback).
    #[derive(Default)]
    pub enum InputMonitorMode [array] {
        #[default]
        Off => ("off", "Off", ["none", "0", "false"]),
        Auto => ("auto", "Auto (Armed)", ["armed", "rec", "when_armed"]),
        On => ("on", "On", ["always", "1", "true"]),
    }
}

impl InputMonitorMode {
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Auto => 1,
            Self::On => 2,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Auto,
            2 => Self::On,
            _ => Self::Off,
        }
    }
}

/// Requested hardware audio input stream and monitoring configuration.
/// Applied independently from [`AudioStreamRequest`] so changing input routing
/// or monitoring never interrupts active output playback.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioInputRequest {
    /// Preferred OS input device name (`None` = inactive; no OS mic stream opened).
    pub input_device: Option<String>,
    /// Channel mapping applied to incoming hardware samples.
    pub mode: AudioInputMode,
    /// Software monitoring policy (`Off` / `Auto` / `On`).
    pub monitor: InputMonitorMode,
}

/// Coarse status of the optional hardware audio input stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum AudioInputStatus {
    /// No audio input device selected or stream closed.
    #[default]
    Inactive = 0,
    /// Hardware audio input stream is open and feeding live meters/capture.
    Running = 1,
    /// Opening or running the audio input stream failed (e.g. disconnected or permission denied).
    Failed = 2,
}

impl AudioInputStatus {
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Running,
            2 => Self::Failed,
            _ => Self::Inactive,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Inactive => "INACTIVE",
            Self::Running => "ACTIVE",
            Self::Failed => "INPUT ERROR",
        }
    }
}

/// Default automatic buffer frame size scaled to `sample_rate` Hz when user config leaves
/// `audio_buffer_size` unset (`1×` `< 72 kHz`, `2×` `72..150 kHz`, `4×` `150..300 kHz`,
/// `8×` `>= 300 kHz`), clamped to `[MIN_AUDIO_BUFFER_FRAMES, MAX_AUDIO_BUFFER_FRAMES]`.
#[inline]
pub const fn default_auto_buffer_frames(sample_rate: u32) -> u32 {
    let base: u32 = if cfg!(debug_assertions) { 1024 } else { 512 };
    let mult: u32 = if sample_rate >= 300_000 {
        8
    } else if sample_rate >= 150_000 {
        4
    } else if sample_rate >= 72_000 {
        2
    } else {
        1
    };
    let scaled = base.saturating_mul(mult);
    if scaled < MIN_AUDIO_BUFFER_FRAMES {
        MIN_AUDIO_BUFFER_FRAMES
    } else if scaled > MAX_AUDIO_BUFFER_FRAMES {
        MAX_AUDIO_BUFFER_FRAMES
    } else {
        scaled
    }
}

/// Requested hardware audio stream settings passed from host/UI to `cadence-engine`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioStreamRequest {
    /// Preferred output device name (`None` = System Default, follows OS default switches).
    pub output_device: Option<String>,
    /// Preferred sample rate in Hz (`None` = Device Default).
    pub sample_rate: Option<u32>,
    /// Preferred callback buffer size in frames (`None` = Auto default clamped to device range).
    pub buffer_frames: Option<u32>,
}

/// Coarse health state of the live audio engine stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum AudioStreamStatus {
    /// No active hardware device (e.g. `--silent` clock or test snapshot).
    #[default]
    Silent = 0,
    /// Hardware audio stream is running normally within callback budget.
    Running = 1,
    /// Callback overload circuit breaker tripped; transport auto-paused and silenced safely.
    Overloaded = 2,
    /// Underlying OS audio stream reported a fatal device/backend error.
    Failed = 3,
}

impl AudioStreamStatus {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Running,
            2 => Self::Overloaded,
            3 => Self::Failed,
            _ => Self::Silent,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Silent => "SILENT",
            Self::Running => "RUNNING",
            Self::Overloaded => "OVERLOAD PAUSED",
            Self::Failed => "STREAM ERROR",
        }
    }
}

/// Fixed lock-free error category stored in audio-thread atomics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum AudioErrorCode {
    #[default]
    None = 0,
    DeviceUnavailable = 1,
    BackendError = 2,
    OverloadCircuitBreaker = 3,
}

impl AudioErrorCode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::DeviceUnavailable,
            2 => Self::BackendError,
            3 => Self::OverloadCircuitBreaker,
            _ => Self::None,
        }
    }

    pub fn message(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::DeviceUnavailable => Some("Audio device disconnected or unavailable"),
            Self::BackendError => Some("OS audio backend stream error"),
            Self::OverloadCircuitBreaker => {
                Some("Audio callback overload — paused safely to prevent glitching")
            }
        }
    }
}

/// Lock-free live audio stream health & callback budget telemetry published on [`AudioSnapshot`](crate::snapshot::AudioSnapshot).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AudioHealth {
    pub status: AudioStreamStatus,
    /// Smoothed EMA ratio of callback execution time to buffer period (`0.0..`, `1.0` = 100%).
    pub cpu_load: f32,
    /// Decaying recent peak callback load ratio (`0.0..`).
    pub peak_cpu_load: f32,
    /// Total callback overruns / scheduling slips since stream start or reset.
    pub xrun_count: u64,
    /// Active hardware callback buffer size in frames (`0` when unknown or silent).
    pub buffer_frames: u32,
    /// Total mixer output Plugin Delay Compensation (PDC) latency in frames.
    pub pdc_latency_frames: u32,
    /// Active hardware output channel count (`0` when silent).
    pub channels: u16,
    /// Active hardware sample bit depth (`16`, `32`, `64`, or `0` when silent).
    pub bit_depth: u16,
    /// True when the active hardware sample format is floating-point (`f32`/`f64`).
    pub sample_format_is_float: bool,
    /// True while the overload circuit breaker is latched (cleared on next Play or Reset).
    pub overloaded: bool,
    /// True when the underlying CPAL stream reported a fatal error.
    pub failed: bool,
    pub error_code: AudioErrorCode,
}

impl AudioHealth {
    /// Approximate one-way hardware buffer latency in milliseconds for a given `sample_rate`.
    pub fn buffer_latency_ms(self, sample_rate: u32) -> Option<f32> {
        if self.buffer_frames == 0 || sample_rate == 0 {
            return None;
        }
        Some(self.buffer_frames as f32 * 1000.0 / sample_rate as f32)
    }

    /// Mixer Plugin Delay Compensation (PDC) latency in milliseconds for a given `sample_rate`.
    pub fn pdc_latency_ms(self, sample_rate: u32) -> f32 {
        if self.pdc_latency_frames == 0 || sample_rate == 0 {
            return 0.0;
        }
        self.pdc_latency_frames as f32 * 1000.0 / sample_rate as f32
    }

    /// Compact human-readable sample format label (e.g. `"32-bit float"`, `"16-bit int"`).
    pub fn format_label(self) -> &'static str {
        match (self.bit_depth, self.sample_format_is_float) {
            (0, _) => "—",
            (32, true) => "32-bit float",
            (64, true) => "64-bit float",
            (32, false) => "32-bit int",
            (24, false) => "24-bit int",
            (16, false) => "16-bit int",
            _ => "32-bit float",
        }
    }
}

/// Pure description of one OS audio input or output device (zero audio-backend dependency).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub is_default: bool,
    pub default_sample_rate: u32,
    pub supported_sample_rates: Vec<u32>,
    pub min_buffer_frames: Option<u32>,
    pub max_buffer_frames: Option<u32>,
    pub channels: u16,
}

/// Snapshot of available OS audio hardware and the currently running audio stream.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioInventory {
    pub outputs: Vec<AudioDeviceInfo>,
    pub inputs: Vec<AudioDeviceInfo>,
    /// Actual OS name of the currently active output device (updates on hot-plug/default switch).
    pub active_output: Option<String>,
    pub active_output_is_default: bool,
    pub active_sample_rate: u32,
    pub active_buffer_frames: u32,
    pub active_channels: u16,
    pub active_format_label: String,
    /// Actual OS name of the currently active audio input stream, if open.
    pub active_input: Option<String>,
    pub active_input_sample_rate: u32,
    pub active_input_channels: u16,
    pub active_input_buffer_frames: u32,
    pub silent_mode: bool,
    pub last_error: Option<String>,
    pub input_last_error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_auto_buffer_frames_scales_with_sample_rate_and_clamps_bounds() {
        let base = if cfg!(debug_assertions) { 1024 } else { 512 };
        for (sr, expected_mult) in [
            (0u32, 1u32),
            (44_100, 1),
            (48_000, 1),
            (71_999, 1),
            (72_000, 2),
            (88_200, 2),
            (96_000, 2),
            (149_999, 2),
            (150_000, 4),
            (176_400, 4),
            (192_000, 4),
            (299_999, 4),
            (300_000, 8),
            (384_000, 8),
        ] {
            let expected =
                (base * expected_mult).clamp(MIN_AUDIO_BUFFER_FRAMES, MAX_AUDIO_BUFFER_FRAMES);
            let actual = default_auto_buffer_frames(sr);
            assert_eq!(actual, expected, "sr={sr}");
            assert!(
                (MIN_AUDIO_BUFFER_FRAMES..=MAX_AUDIO_BUFFER_FRAMES).contains(&actual),
                "sr={sr}: {actual} out of supported range"
            );
        }
    }
}
