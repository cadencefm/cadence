//! Frontend- and engine-neutral runtime boundary types.
//!
//! Pure data structures shared across `core`, `engine`, `app`, `gui`,
//! and the host binary without pulling audio/MIDI/windowing crates into the
//! domain or controller layers.
use crate::mixer::{RackRef, MAX_EFFECT_DEVICES, MAX_RACKS, MAX_RACK_MODULATORS};
use crate::rack::{ModuleSampleKey, MAX_CABLES_PER_ZONE, MAX_MODULES_PER_ZONE};
use crate::sampler::SampleData;
use std::sync::Arc;

pub type SampleBank = Vec<(ModuleSampleKey, Arc<SampleData>)>;

/// Sort a [`SampleBank`] in ascending key order (deduplicating duplicate keys,
/// preserving the first entry per key) so real-time audio lookups run in strict
/// `O(log N)` binary search with zero allocations.
#[inline]
pub fn sort_sample_bank(bank: &mut SampleBank) {
    if !bank.is_sorted_by_key(|(key, _)| *key) {
        bank.sort_by_key(|(key, _)| *key);
    }
    bank.dedup_by_key(|(key, _)| *key);
}

/// Strict `O(log N)` binary-search lookup inside a sorted [`SampleBank`],
/// returning `(slot_index, &Arc<SampleData>)`.
#[inline]
pub fn lookup_sample_in_bank(
    bank: &[(ModuleSampleKey, Arc<SampleData>)],
    key: ModuleSampleKey,
) -> Option<(usize, &Arc<SampleData>)> {
    debug_assert!(
        bank.is_sorted_by_key(|(id, _)| *id),
        "SampleBank must be sorted by key before binary-search lookup"
    );
    bank.binary_search_by_key(&key, |(id, _)| *id)
        .ok()
        .map(|idx| (idx, &bank[idx].1))
}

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

crate::define_choice_enum! {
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

crate::define_choice_enum! {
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

/// Lock-free capture gate phase published atomically between output transport,
/// input callback, and host recorder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum CapturePhase {
    #[default]
    Idle = 0,
    /// Waiting for quantized `punch_in_step` (or immediate start).
    Armed = 1,
    /// Actively pushing hardware input frames into the lock-free capture ring.
    Recording = 2,
    /// Collecting post-punch-out latency compensation tail frames before sealing.
    Finishing = 3,
}

impl CapturePhase {
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Armed,
            2 => Self::Recording,
            3 => Self::Finishing,
            _ => Self::Idle,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle => "IDLE",
            Self::Armed => "ARM",
            Self::Recording => "REC",
            Self::Finishing => "FINISHING",
        }
    }
}

/// Transport-synchronized capture gate specification sent when arming audio recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureArmSpec {
    /// When `true`, wait for transport to reach `punch_in_step` before opening capture;
    /// when `false`, begin capturing immediately regardless of transport playback state.
    pub quantized: bool,
    /// Target step at which quantized capture begins.
    pub punch_in_step: u64,
    /// Optional automatic punch-out step (e.g. loop end or fixed bar count).
    pub punch_out_step: Option<u64>,
    /// The musician's own correction to the measured round trip, in milliseconds.
    pub latency_trim_ms: f32,
}

/// Which of the collected frames belong to a recording, at the input's own rate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureSpan {
    /// How late the input runs behind the song. The recording starts this many frames in, or with
    /// this much silence when negative.
    pub latency: i32,
    /// The exact length, when the song chose the end. Otherwise it lasts until the last frame.
    pub length: Option<u64>,
}

/// Lock-free live audio input metering, monitoring, and capture gate telemetry
/// published on [`AudioSnapshot`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AudioInputTelemetry {
    pub status: AudioInputStatus,
    pub sample_rate: u32,
    pub channels: u16,
    pub buffer_frames: u32,
    pub peak: [f32; 2],
    pub peak_hold: [f32; 2],
    pub clipped: bool,
    /// True once an active input stream has delivered sustained bit-for-bit `0.0` silence
    /// (strong indicator of OS microphone privacy muting, e.g. macOS TCC, or muted input hardware).
    pub digital_silence: bool,
    pub mode: AudioInputMode,
    pub monitor_mode: InputMonitorMode,
    pub monitoring: bool,
    pub capture_phase: CapturePhase,
    pub capture_start_step: u64,
    pub capture_end_step: u64,
    pub capture_span: CaptureSpan,
    pub captured_frames: u64,
    pub dropped_frames: u64,
}

impl AudioInputTelemetry {
    /// Estimated total round-trip recording latency in milliseconds (input buffer + output buffer
    /// + mixer PDC latency + manual user trim), or `None` when input sample rate is unknown.
    pub fn round_trip_latency_ms(
        self,
        output_health: AudioHealth,
        output_sample_rate: u32,
        trim_ms: f32,
    ) -> Option<f32> {
        if self.sample_rate == 0 {
            return None;
        }
        let in_ms = if self.buffer_frames > 0 {
            self.buffer_frames as f32 * 1000.0 / self.sample_rate as f32
        } else {
            0.0
        };
        let out_ms = output_health
            .buffer_latency_ms(output_sample_rate)
            .unwrap_or(0.0);
        let pdc_ms = output_health.pdc_latency_ms(output_sample_rate);
        let trim = if trim_ms.is_finite() { trim_ms } else { 0.0 };
        Some(in_ms + out_ms + pdc_ms + trim)
    }

    /// Estimated total round-trip latency converted to capture frames (signed; positive trims
    /// leading latency samples, negative pads silence).
    pub fn round_trip_latency_frames(
        self,
        output_health: AudioHealth,
        output_sample_rate: u32,
        trim_ms: f32,
    ) -> i32 {
        let Some(ms) = self.round_trip_latency_ms(output_health, output_sample_rate, trim_ms)
        else {
            return 0;
        };
        (f64::from(ms) * f64::from(self.sample_rate) / 1000.0).round() as i32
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

/// Lock-free live audio stream health & callback budget telemetry published on [`AudioSnapshot`].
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

/// One transport gesture, published atomically and ordered with live key events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportIntent {
    Play {
        playing: bool,
    },
    /// Seek transport position without cutting ringing voices or effect tails.
    Seek {
        step: u64,
    },
    /// Stop and silence voices/mixer, seeking to `step` (document boundary / shutdown).
    Reset {
        step: u64,
    },
    /// End every sounding source and let its tails ring. Playback and position stay as they are.
    /// With `or_rings`, when no source is left to end, fade what they left ringing in the racks.
    FadeSources {
        or_rings: bool,
    },
}

/// A rack-local control signal. Silence is a valid sample, distinct from a missing or bypassed source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackModOutput {
    id: std::num::NonZeroU16,
    signal: f32,
}

impl RackModOutput {
    pub fn new(id: u16, signal: f32) -> Option<Self> {
        let id = std::num::NonZeroU16::new(id)?;
        signal.is_finite().then_some(Self { id, signal })
    }

    pub const fn id(self) -> u16 {
        self.id.get()
    }

    pub const fn signal(self) -> f32 {
        self.signal
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackMeter {
    pub rack: RackRef,
    /// Current LFO and envelope outputs, addressed by stable rack-local ID, before link depth.
    pub modulators: [Option<RackModOutput>; MAX_RACK_MODULATORS],
    pub input_peak: [f32; 2],
    pub input_peak_hold: [f32; 2],
    pub output_peak: [f32; 2],
    pub output_peak_hold: [f32; 2],
    /// Smoothed post-fader stereo RMS (`[left, right]`, linear `0.0..`).
    pub output_rms: [f32; 2],
    /// Smoothed stereo phase correlation (`-1.0` inverted, `0.0` uncorrelated, `+1.0` mono/in-phase).
    pub stereo_correlation: f32,
    /// Informational 32-bit float headroom flag: true when an internal float bus
    /// exceeds 0 dBFS (`> 1.0`) on input or output (does NOT mean audible clipping!).
    pub hot: bool,
    /// True digital clipping flag: strictly true when non-finite occurs anywhere OR
    /// Master post-chain post-fader output exceeds `1.0` (0 dBFS DAC/WAV ceiling).
    pub clipped: bool,
}

impl RackMeter {
    pub fn modulator_output(&self, id: u16) -> Option<f32> {
        self.modulators
            .iter()
            .flatten()
            .find(|sample| sample.id() == id)
            .map(|sample| sample.signal())
    }
}

impl Default for RackMeter {
    fn default() -> Self {
        Self {
            rack: RackRef::Master,
            modulators: [None; MAX_RACK_MODULATORS],
            input_peak: [0.0; 2],
            input_peak_hold: [0.0; 2],
            output_peak: [0.0; 2],
            output_peak_hold: [0.0; 2],
            output_rms: [0.0; 2],
            stereo_correlation: 0.0,
            hot: false,
            clipped: false,
        }
    }
}

/// Live zero-alloc telemetry for one active rack-chain effect device.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EffectMeter {
    pub device_id: u64,
    /// Current dynamics gain reduction in dB (`>= 0.0`, `0.0` when inactive/bypassed).
    pub gain_reduction_db: f32,
    /// Peak-held dynamics gain reduction in dB (`>= 0.0`, 1.5s hold + decay).
    pub gr_hold_db: f32,
}

/// Live zero-alloc per-module and per-cable peak telemetry for one watched Eurorack
/// Modular Rack zone (`(rack_id, zone_id)`), published on [`AudioSnapshot`].
///
/// Audio modules and `InPort::In` cables report unclamped 32-bit float linear peaks
/// (`> 1.0` indicates internal float headroom); CV/Env/LFO modules and non-audio
/// modulation cables report normalized `0.0..=1.0` activity magnitudes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackActivityTelemetry {
    /// Watched Voice Rack ID (`0` when inactive / no Patchbay target is watched).
    pub rack_id: u64,
    /// Watched zone ID inside `rack_id`.
    pub zone_id: u16,
    pub module_count: u8,
    pub module_ids: [u16; MAX_MODULES_PER_ZONE],
    pub module_peaks: [f32; MAX_MODULES_PER_ZONE],
    pub cable_count: u8,
    pub cable_ids: [u16; MAX_CABLES_PER_ZONE],
    pub cable_peaks: [f32; MAX_CABLES_PER_ZONE],
}

impl Default for RackActivityTelemetry {
    fn default() -> Self {
        Self {
            rack_id: 0,
            zone_id: 0,
            module_count: 0,
            module_ids: [0; MAX_MODULES_PER_ZONE],
            module_peaks: [0.0; MAX_MODULES_PER_ZONE],
            cable_count: 0,
            cable_ids: [0; MAX_CABLES_PER_ZONE],
            cable_peaks: [0.0; MAX_CABLES_PER_ZONE],
        }
    }
}

impl RackActivityTelemetry {
    /// Create a zeroed telemetry snapshot bound to `(rack_id, zone_id)`.
    #[inline]
    pub fn for_zone(rack_id: u64, zone_id: u16) -> Self {
        Self {
            rack_id,
            zone_id,
            ..Self::default()
        }
    }

    #[inline]
    pub const fn is_active(&self) -> bool {
        self.rack_id != 0
    }

    #[inline]
    pub const fn is_for(&self, rack_id: u64, zone_id: u16) -> bool {
        self.rack_id != 0 && self.rack_id == rack_id && self.zone_id == zone_id
    }

    /// Peak output magnitude for `module_id` (`0.0` if absent or non-finite).
    #[inline]
    pub fn module_peak(&self, module_id: u16) -> f32 {
        lookup_tracked_peak(
            &self.module_ids,
            &self.module_peaks,
            self.module_count,
            MAX_MODULES_PER_ZONE,
            module_id,
        )
    }

    /// Peak signal magnitude carried on `cable_id` (`0.0` if absent or non-finite).
    #[inline]
    pub fn cable_peak(&self, cable_id: u16) -> f32 {
        lookup_tracked_peak(
            &self.cable_ids,
            &self.cable_peaks,
            self.cable_count,
            MAX_CABLES_PER_ZONE,
            cable_id,
        )
    }

    /// Record or raise `module_id`'s peak magnitude in place (zero allocations).
    #[inline]
    pub fn merge_module_peak(&mut self, module_id: u16, peak: f32) {
        upsert_tracked_peak(
            &mut self.module_ids,
            &mut self.module_peaks,
            &mut self.module_count,
            MAX_MODULES_PER_ZONE,
            module_id,
            peak,
            true,
        );
    }

    /// Record or raise `cable_id`'s peak magnitude in place (zero allocations).
    #[inline]
    pub fn merge_cable_peak(&mut self, cable_id: u16, peak: f32) {
        upsert_tracked_peak(
            &mut self.cable_ids,
            &mut self.cable_peaks,
            &mut self.cable_count,
            MAX_CABLES_PER_ZONE,
            cable_id,
            peak,
            true,
        );
    }

    /// Set `module_id`'s peak magnitude directly (overwriting any existing value).
    #[inline]
    pub fn set_module_peak(&mut self, module_id: u16, peak: f32) {
        upsert_tracked_peak(
            &mut self.module_ids,
            &mut self.module_peaks,
            &mut self.module_count,
            MAX_MODULES_PER_ZONE,
            module_id,
            peak,
            false,
        );
    }

    /// Set `cable_id`'s peak magnitude directly (overwriting any existing value).
    #[inline]
    pub fn set_cable_peak(&mut self, cable_id: u16, peak: f32) {
        upsert_tracked_peak(
            &mut self.cable_ids,
            &mut self.cable_peaks,
            &mut self.cable_count,
            MAX_CABLES_PER_ZONE,
            cable_id,
            peak,
            false,
        );
    }

    /// Apply uniform exponential decay across all tracked module and cable peaks,
    /// snapping sub-floor tails strictly to `0.0`.
    #[inline]
    pub fn decay_all(&mut self, factor: f32, floor: f32) {
        let f = if factor.is_finite() {
            factor.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mc = usize::from(self.module_count).min(MAX_MODULES_PER_ZONE);
        decay_tracked_peaks(&mut self.module_peaks[..mc], f, floor);
        let cc = usize::from(self.cable_count).min(MAX_CABLES_PER_ZONE);
        decay_tracked_peaks(&mut self.cable_peaks[..cc], f, floor);
    }

    /// Merge all module and cable peaks from `other` (preserving max per ID) when
    /// both track the same `(rack_id, zone_id)`.
    pub fn merge_from(&mut self, other: &Self) {
        if !other.is_for(self.rack_id, self.zone_id) {
            return;
        }
        let mc = usize::from(other.module_count).min(MAX_MODULES_PER_ZONE);
        for i in 0..mc {
            self.merge_module_peak(other.module_ids[i], other.module_peaks[i]);
        }
        let cc = usize::from(other.cable_count).min(MAX_CABLES_PER_ZONE);
        for i in 0..cc {
            self.merge_cable_peak(other.cable_ids[i], other.cable_peaks[i]);
        }
    }
}

#[inline]
fn lookup_tracked_peak(ids: &[u16], peaks: &[f32], count: u8, cap: usize, target_id: u16) -> f32 {
    let n = usize::from(count).min(cap);
    for i in 0..n {
        if ids[i] == target_id {
            let peak = peaks[i];
            return if peak.is_finite() { peak.max(0.0) } else { 0.0 };
        }
    }
    0.0
}

#[inline]
fn upsert_tracked_peak(
    ids: &mut [u16],
    peaks: &mut [f32],
    count: &mut u8,
    cap: usize,
    target_id: u16,
    peak: f32,
    merge_max: bool,
) {
    let sanitized = if peak.is_finite() { peak.max(0.0) } else { 0.0 };
    let n = usize::from(*count).min(cap);
    for i in 0..n {
        if ids[i] == target_id {
            if !merge_max || sanitized > peaks[i] {
                peaks[i] = sanitized;
            }
            return;
        }
    }
    if n < cap {
        ids[n] = target_id;
        peaks[n] = sanitized;
        *count = (n + 1) as u8;
    }
}

#[inline]
fn decay_tracked_peaks(peaks: &mut [f32], factor: f32, floor: f32) {
    for peak in peaks {
        let next = *peak * factor;
        *peak = if next < floor || !next.is_finite() {
            0.0
        } else {
            next
        };
    }
}

#[derive(Clone, Debug)]
pub struct AudioSnapshot {
    pub playing: bool,
    pub absolute_step: u64,
    /// Sub-step progress in `[0.0, 1.0)`, published tear-free with `absolute_step`
    /// every control block (~1.3 ms at 48 kHz) for smooth 60/120fps playheads.
    pub step_fraction: f32,
    pub peak: f32,
    pub peak_left: f32,
    pub peak_right: f32,
    pub waveform: Vec<f32>,
    pub sample_rate: u32,
    pub track_ids: [u64; MAX_RACKS],
    pub track_count: usize,
    /// Dry voice signals and post-fader Bus and Return signals, keyed by rack ID.
    pub track_waveforms: Vec<Vec<f32>>,
    pub event_overflows: u64,
    pub rack_meters: Vec<RackMeter>,
    /// Fixed-size zero-alloc live effect metering (e.g. dynamics gain reduction dB).
    pub effect_meters: [EffectMeter; MAX_EFFECT_DEVICES],
    pub effect_meter_count: usize,
    /// Fixed-size zero-alloc live Eurorack Patchbay per-module and per-cable telemetry.
    pub rack_activity: RackActivityTelemetry,
    pub pending: bool,
    /// The step the transport triggers next; live boundaries are computed from it.
    pub next_step: u64,
    /// Live stream health, callback CPU budget utilization, and xrun/overload state.
    pub health: AudioHealth,
    /// Live hardware audio input metering, software monitoring, and capture gate telemetry.
    pub input: AudioInputTelemetry,
    /// Live hardware audio input oscilloscope trace (populated when input stream is running).
    pub input_waveform: Vec<f32>,
    /// True while any off-timeline preview/audition voice is active (including natural release tail).
    pub audition_active: bool,
    /// Monotonic generation echoed by the audio thread once an audition request is observed,
    /// preventing async `observe_snapshot` races from prematurely clearing UI preview state.
    pub audition_generation: u32,
}

impl Default for AudioSnapshot {
    fn default() -> Self {
        Self {
            playing: false,
            absolute_step: 0,
            step_fraction: 0.0,
            peak: 0.0,
            peak_left: 0.0,
            peak_right: 0.0,
            waveform: Vec::new(),
            sample_rate: 0,
            track_ids: [0; MAX_RACKS],
            track_count: 0,
            track_waveforms: Vec::new(),
            event_overflows: 0,
            rack_meters: Vec::new(),
            effect_meters: [EffectMeter::default(); MAX_EFFECT_DEVICES],
            effect_meter_count: 0,
            rack_activity: RackActivityTelemetry::default(),
            pending: false,
            next_step: 0,
            health: AudioHealth::default(),
            input: AudioInputTelemetry::default(),
            input_waveform: Vec::new(),
            audition_active: false,
            audition_generation: 0,
        }
    }
}

impl AudioSnapshot {
    /// True when any live audio visual (transport, audition voice, master/dry/input scopes,
    /// decaying channel peak/RMS/hold meters, effect gain-reduction holds, or watched
    /// Rack Patchbay LEDs) is above silence and requires active UI refresh.
    pub fn has_visual_activity(&self) -> bool {
        const EPS: f32 = 1e-4;
        if self.playing || self.audition_active {
            return true;
        }
        if self.peak > EPS || self.peak_left > EPS || self.peak_right > EPS {
            return true;
        }
        if self.input.status == AudioInputStatus::Running
            && (self.input.peak[0] > EPS
                || self.input.peak[1] > EPS
                || self.input.peak_hold[0] > EPS
                || self.input.peak_hold[1] > EPS
                || self.input.capture_phase != CapturePhase::Idle)
        {
            return true;
        }
        if self
            .waveform
            .iter()
            .any(|&s| s.is_finite() && s.abs() > EPS)
        {
            return true;
        }
        if self
            .track_waveforms
            .iter()
            .any(|w| w.iter().any(|&s| s.is_finite() && s.abs() > EPS))
        {
            return true;
        }
        if self
            .input_waveform
            .iter()
            .any(|&s| s.is_finite() && s.abs() > EPS)
        {
            return true;
        }
        if self.rack_meters.iter().any(|m| {
            m.input_peak[0] > EPS
                || m.input_peak[1] > EPS
                || m.input_peak_hold[0] > EPS
                || m.input_peak_hold[1] > EPS
                || m.output_peak[0] > EPS
                || m.output_peak[1] > EPS
                || m.output_peak_hold[0] > EPS
                || m.output_peak_hold[1] > EPS
                || m.output_rms[0] > EPS
                || m.output_rms[1] > EPS
        }) {
            return true;
        }
        let em_count = self.effect_meter_count.min(MAX_EFFECT_DEVICES);
        if self.effect_meters[..em_count]
            .iter()
            .any(|m| m.gain_reduction_db > EPS || m.gr_hold_db > EPS)
        {
            return true;
        }
        if self.rack_activity.is_active() {
            let mc = usize::from(self.rack_activity.module_count).min(MAX_MODULES_PER_ZONE);
            if self.rack_activity.module_peaks[..mc]
                .iter()
                .any(|&p| p.is_finite() && p > EPS)
            {
                return true;
            }
            let cc = usize::from(self.rack_activity.cable_count).min(MAX_CABLES_PER_ZONE);
            if self.rack_activity.cable_peaks[..cc]
                .iter()
                .any(|&p| p.is_finite() && p > EPS)
            {
                return true;
            }
        }
        false
    }
    pub fn rack_meter(&self, rack: RackRef) -> Option<&RackMeter> {
        self.rack_meters.iter().find(|meter| meter.rack == rack)
    }

    pub fn rack_mod_output(&self, rack: RackRef, id: u16) -> Option<f32> {
        self.rack_meter(rack)?.modulator_output(id)
    }

    pub fn effect_meter(&self, device_id: u64) -> Option<&EffectMeter> {
        self.effect_meters
            .iter()
            .take(self.effect_meter_count.min(MAX_EFFECT_DEVICES))
            .find(|meter| meter.device_id == device_id)
    }

    pub fn effect_gain_reduction_db(&self, device_id: u64) -> f32 {
        self.effect_meter(device_id).map_or(0.0, |m| {
            if m.gain_reduction_db.is_finite() {
                m.gain_reduction_db.max(0.0)
            } else {
                0.0
            }
        })
    }

    pub fn effect_gr_hold_db(&self, device_id: u64) -> f32 {
        self.effect_meter(device_id).map_or(0.0, |m| {
            if m.gr_hold_db.is_finite() {
                m.gr_hold_db.max(0.0)
            } else {
                0.0
            }
        })
    }

    pub fn set_effect_meter(&mut self, device_id: u64, gain_reduction_db: f32, gr_hold_db: f32) {
        let gr = if gain_reduction_db.is_finite() {
            gain_reduction_db.max(0.0)
        } else {
            0.0
        };
        let hold = if gr_hold_db.is_finite() {
            gr_hold_db.max(gr)
        } else {
            gr
        };
        let count = self.effect_meter_count.min(MAX_EFFECT_DEVICES);
        if let Some(existing) = self.effect_meters[..count]
            .iter_mut()
            .find(|m| m.device_id == device_id)
        {
            existing.gain_reduction_db = gr;
            existing.gr_hold_db = hold;
            return;
        }
        if count < MAX_EFFECT_DEVICES {
            self.effect_meters[count] = EffectMeter {
                device_id,
                gain_reduction_db: gr,
                gr_hold_db: hold,
            };
            self.effect_meter_count = count + 1;
        }
    }

    pub fn track_waveform(&self, rack_id: u64) -> &[f32] {
        self.track_ids
            .iter()
            .take(self.track_count.min(MAX_RACKS))
            .position(|&id| id == rack_id)
            .and_then(|index| self.track_waveforms.get(index))
            .map_or(&[], Vec::as_slice)
    }

    /// Live peak magnitude for `module_id` in `(rack_id, zone_id)` (`0.0` when unwatched/silent).
    #[inline]
    pub fn rack_module_peak(&self, rack_id: u64, zone_id: u16, module_id: u16) -> f32 {
        if self.rack_activity.is_for(rack_id, zone_id) {
            self.rack_activity.module_peak(module_id)
        } else {
            0.0
        }
    }

    /// Live peak magnitude for `cable_id` in `(rack_id, zone_id)` (`0.0` when unwatched/silent).
    #[inline]
    pub fn rack_cable_peak(&self, rack_id: u64, zone_id: u16, cable_id: u16) -> f32 {
        if self.rack_activity.is_for(rack_id, zone_id) {
            self.rack_activity.cable_peak(cable_id)
        } else {
            0.0
        }
    }

    /// Install a [`RackActivityTelemetry`] snapshot on this [`AudioSnapshot`].
    #[inline]
    pub fn set_rack_activity(&mut self, telemetry: RackActivityTelemetry) {
        self.rack_activity = telemetry;
    }
}

/// A complete scan of one MIDI direction. The previous endpoint may have
/// disappeared even if another device now has the very same display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiPortScan {
    pub names: Vec<String>,
    pub connection_lost: bool,
}

impl From<Vec<String>> for MidiPortScan {
    fn from(names: Vec<String>) -> Self {
        Self {
            names,
            connection_lost: false,
        }
    }
}

/// A transport gap is ordered between accepted events. It also arrives
/// when the lost event was the last key release before the input went idle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiInputEvent {
    Message(MidiMessage),
    Lost(std::num::NonZeroU64),
}

impl From<MidiMessage> for MidiInputEvent {
    fn from(message: MidiMessage) -> Self {
        Self::Message(message)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiMessage {
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    NoteOff {
        channel: u8,
        note: u8,
    },
    ProgramChange {
        channel: u8,
        program: u8,
    },
    Control {
        channel: u8,
        controller: u8,
        value: u8,
    },
    PitchBend {
        channel: u8,
        /// Signed 14-bit pitch bend (`-8192..=8191`, `0` = center).
        value: i16,
    },
    /// Universal MIDI Machine Control SysEx (`F0 7F <dev> 06 <cmd> F7`):
    /// `0x01` Stop, `0x02` Play, `0x06` Record, `0x09` Pause.
    Mmc {
        command: u8,
    },
}

impl MidiMessage {
    /// Longest message this type can hold, an MMC SysEx.
    pub const MAX_BYTES: usize = 6;

    /// Writes the message into `buffer` and returns the bytes to send. `None` means a
    /// field is outside its MIDI range, so [`Self::parse`] could not read it back.
    pub fn encode(self, buffer: &mut [u8; Self::MAX_BYTES]) -> Option<&[u8]> {
        let mut write = |bytes: &[u8]| {
            buffer[..bytes.len()].copy_from_slice(bytes);
            bytes.len()
        };
        let len = match self {
            Self::NoteOn {
                channel,
                note,
                velocity,
            } => write(&[0x90 | channel, note, velocity]),
            Self::NoteOff { channel, note } => write(&[0x80 | channel, note, 0]),
            Self::Control {
                channel,
                controller,
                value,
            } => write(&[0xb0 | channel, controller, value]),
            Self::ProgramChange { channel, program } => write(&[0xc0 | channel, program]),
            Self::PitchBend { channel, value } => {
                let raw = i32::from(value) + 8192;
                write(&[0xe0 | channel, (raw & 0x7f) as u8, (raw >> 7) as u8])
            }
            Self::Mmc { command } => write(&[0xf0, 0x7f, 0x7f, 0x06, command, 0xf7]),
        };
        let bytes = &buffer[..len];
        (Self::parse(bytes) == Some(self)).then_some(bytes)
    }

    /// Parse a channel-voice message or universal MMC transport SysEx.
    /// A Note On with zero velocity is normalized to a Note Off.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let (&status, data) = bytes.split_first()?;
        if status == 0xf0 {
            // Standard MMC SysEx: F0 7F <device_id> 06 <command> F7
            if bytes.len() == 6
                && bytes[1] == 0x7f
                && bytes[2] < 0x80
                && bytes[3] == 0x06
                && bytes[4] < 0x80
                && bytes[bytes.len() - 1] == 0xf7
            {
                return Some(Self::Mmc { command: bytes[4] });
            }
            return None;
        }
        let channel = status & 0x0f;
        let byte = |i: usize| data.get(i).copied().filter(|b| *b < 0x80);
        match status & 0xf0 {
            0x80 => Some(Self::NoteOff {
                channel,
                note: byte(0)?,
            }),
            0x90 => {
                let note = byte(0)?;
                match byte(1)? {
                    0 => Some(Self::NoteOff { channel, note }),
                    velocity => Some(Self::NoteOn {
                        channel,
                        note,
                        velocity,
                    }),
                }
            }
            0xb0 => Some(Self::Control {
                channel,
                controller: byte(0)?,
                value: byte(1)?,
            }),
            0xc0 => Some(Self::ProgramChange {
                channel,
                program: byte(0)?,
            }),
            0xe0 => {
                let lsb = i16::from(byte(0)?);
                let msb = i16::from(byte(1)?);
                Some(Self::PitchBend {
                    channel,
                    value: ((msb << 7) | lsb) - 8192,
                })
            }
            _ => None,
        }
    }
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

    #[test]
    fn round_trip_latency_includes_input_output_pdc_and_trim_across_sample_rates() {
        for sr in [44_100u32, 48_000, 96_000, 192_000] {
            let input_buf = 256u32;
            let output_buf = 512u32;
            let pdc_frames = ((f64::from(sr) * 0.0015).round() as u32) * 2;
            let trim_ms = 1.5_f32;

            let tel = AudioInputTelemetry {
                sample_rate: sr,
                buffer_frames: input_buf,
                ..AudioInputTelemetry::default()
            };
            let health_no_pdc = AudioHealth {
                buffer_frames: output_buf,
                pdc_latency_frames: 0,
                ..AudioHealth::default()
            };
            let health_with_pdc = AudioHealth {
                buffer_frames: output_buf,
                pdc_latency_frames: pdc_frames,
                ..AudioHealth::default()
            };

            let ms_no_pdc = tel
                .round_trip_latency_ms(health_no_pdc, sr, trim_ms)
                .expect("valid sample rate");
            let ms_with_pdc = tel
                .round_trip_latency_ms(health_with_pdc, sr, trim_ms)
                .expect("valid sample rate");
            let expected_pdc_ms = pdc_frames as f32 * 1000.0 / sr as f32;
            assert!(
                ((ms_with_pdc - ms_no_pdc) - expected_pdc_ms).abs() < 1e-4,
                "sr={sr}: pdc delta mismatch: got {}, expected {expected_pdc_ms}",
                ms_with_pdc - ms_no_pdc
            );

            let expected_total_frames = (f64::from(input_buf + output_buf + pdc_frames)
                + f64::from(trim_ms) * f64::from(sr) / 1000.0)
                .round() as i32;
            assert_eq!(
                tel.round_trip_latency_frames(health_with_pdc, sr, trim_ms),
                expected_total_frames,
                "sr={sr}: round_trip_latency_frames mismatch"
            );
        }

        // Unknown input sample rate returns None / 0 frames, and non-finite trim is sanitized to 0.
        let unknown = AudioInputTelemetry::default();
        assert_eq!(
            unknown.round_trip_latency_ms(AudioHealth::default(), 48_000, 0.0),
            None
        );
        assert_eq!(
            unknown.round_trip_latency_frames(AudioHealth::default(), 48_000, 0.0),
            0
        );
        let tel_48 = AudioInputTelemetry {
            sample_rate: 48_000,
            buffer_frames: 240,
            ..AudioInputTelemetry::default()
        };
        let health_48 = AudioHealth {
            buffer_frames: 480,
            pdc_latency_frames: 72,
            ..AudioHealth::default()
        };
        let ms_nan = tel_48
            .round_trip_latency_ms(health_48, 48_000, f32::NAN)
            .unwrap();
        assert!((ms_nan - (792.0 * 1000.0 / 48_000.0)).abs() < 1e-4);
    }

    #[test]
    fn rack_activity_telemetry_merges_decays_and_sanitizes_non_finite() {
        let mut tel = RackActivityTelemetry::for_zone(7, 2);
        assert!(tel.is_for(7, 2));
        assert!(!tel.is_for(7, 3));
        assert!(!tel.is_for(8, 2));

        tel.merge_module_peak(1, 0.4);
        tel.merge_module_peak(1, 0.9);
        tel.merge_module_peak(1, 0.2); // lower value must not overwrite higher peak
        tel.merge_module_peak(2, f32::NAN);
        tel.merge_cable_peak(10, 0.65);
        tel.merge_cable_peak(11, -3.0);

        assert!((tel.module_peak(1) - 0.9).abs() < 1e-6);
        assert_eq!(tel.module_peak(2), 0.0);
        assert_eq!(tel.module_peak(99), 0.0);
        assert!((tel.cable_peak(10) - 0.65).abs() < 1e-6);
        assert_eq!(tel.cable_peak(11), 0.0);

        let mut snap = AudioSnapshot::default();
        snap.set_rack_activity(tel);
        assert!((snap.rack_module_peak(7, 2, 1) - 0.9).abs() < 1e-6);
        assert_eq!(snap.rack_module_peak(7, 1, 1), 0.0);
        assert!((snap.rack_cable_peak(7, 2, 10) - 0.65).abs() < 1e-6);

        tel.decay_all(0.5, 1e-4);
        assert!((tel.module_peak(1) - 0.45).abs() < 1e-6);
        assert!((tel.cable_peak(10) - 0.325).abs() < 1e-6);
        tel.decay_all(1e-6, 1e-4);
        assert_eq!(tel.module_peak(1), 0.0);
        assert_eq!(tel.cable_peak(10), 0.0);
    }

    #[test]
    fn sample_bank_sort_dedup_and_binary_search_lookup() {
        let mk = |name: &str, frames: usize| {
            Arc::new(SampleData {
                path_label: format!("{name}.wav"),
                resolved_path: std::path::PathBuf::from(format!("{name}.wav")),
                name: name.into(),
                sample_rate: 48_000,
                channels: 1,
                frames,
                left: vec![0.25; frames].into_boxed_slice(),
                right: None,
                peaks: vec![(0.25, 0.25); 1].into_boxed_slice(),
                meta: crate::sampler::SampleMetadata::default(),
            })
        };
        let k10 = crate::rack::module_sample_key(10, 1, 1);
        let k15 = crate::rack::module_sample_key(15, 1, 1);
        let k20 = crate::rack::module_sample_key(20, 1, 1);
        let k30 = crate::rack::module_sample_key(30, 1, 1);
        let mut bank: SampleBank = vec![
            (k30, mk("thirty", 30)),
            (k10, mk("ten-first", 10)),
            (k20, mk("twenty", 20)),
            (k10, mk("ten-dup", 99)),
        ];
        sort_sample_bank(&mut bank);
        assert_eq!(bank.len(), 3);
        assert_eq!(bank[0].0, k10);
        assert_eq!(
            bank[0].1.frames, 10,
            "stable sort + dedup preserves first entry"
        );
        assert_eq!(bank[1].0, k20);
        assert_eq!(bank[2].0, k30);

        let (idx, data) = lookup_sample_in_bank(&bank, k20).expect("present key");
        assert_eq!(idx, 1);
        assert_eq!(data.frames, 20);
        assert!(lookup_sample_in_bank(&bank, k15).is_none());
    }

    #[test]
    fn audio_snapshot_visual_activity_audition_generation_and_stereo_meter_defaults() {
        let mut snap = AudioSnapshot::default();
        assert_eq!(snap.audition_generation, 0);
        assert!(!snap.audition_active);
        assert!(!snap.has_visual_activity());

        let meter = RackMeter::default();
        assert_eq!(meter.output_rms, [0.0, 0.0]);
        assert_eq!(meter.stereo_correlation, 0.0);

        snap.audition_active = true;
        assert!(snap.has_visual_activity());
        snap.audition_active = false;
        snap.peak = 0.05;
        assert!(snap.has_visual_activity());
        snap.peak = 0.0;
        snap.playing = true;
        assert!(snap.has_visual_activity());

        assert_eq!(AudioHealth::default().format_label(), "—");
        // MMC SysEx with invalid high-bit data byte must not parse as a transport command.
        assert!(MidiMessage::parse(&[0xF0, 0x7F, 0x80, 0x06, 0x02, 0xF7]).is_none());
        assert_eq!(
            MidiMessage::parse(&[0xF0, 0x7F, 0x7F, 0x06, 0x02, 0xF7]),
            Some(MidiMessage::Mmc { command: 0x02 })
        );
    }

    #[test]
    fn midi_messages_encode_to_the_bytes_that_parse_back() {
        use MidiMessage::*;
        let cases: &[(MidiMessage, &[u8])] = &[
            (
                NoteOn {
                    channel: 15,
                    note: 127,
                    velocity: 1,
                },
                &[0x9f, 127, 1],
            ),
            (
                NoteOff {
                    channel: 9,
                    note: 36,
                },
                &[0x89, 36, 0],
            ),
            (
                Control {
                    channel: 0,
                    controller: 86,
                    value: 100,
                },
                &[0xb0, 86, 100],
            ),
            (
                ProgramChange {
                    channel: 3,
                    program: 10,
                },
                &[0xc3, 10],
            ),
            (
                PitchBend {
                    channel: 2,
                    value: -8192,
                },
                &[0xe2, 0, 0],
            ),
            (
                PitchBend {
                    channel: 2,
                    value: 8191,
                },
                &[0xe2, 127, 127],
            ),
            (Mmc { command: 2 }, &[0xf0, 0x7f, 0x7f, 0x06, 2, 0xf7]),
        ];
        let mut buffer = [0; MidiMessage::MAX_BYTES];
        for &(message, expected) in cases {
            assert_eq!(message.encode(&mut buffer), Some(expected));
        }
        for out_of_range in [
            NoteOn {
                channel: 16,
                note: 60,
                velocity: 1,
            },
            NoteOn {
                channel: 0,
                note: 60,
                velocity: 0,
            },
            NoteOff {
                channel: 0,
                note: 128,
            },
            Control {
                channel: 0,
                controller: 1,
                value: 128,
            },
            PitchBend {
                channel: 0,
                value: -8193,
            },
            PitchBend {
                channel: 0,
                value: 8192,
            },
            Mmc { command: 0x80 },
        ] {
            assert_eq!(out_of_range.encode(&mut buffer), None, "{out_of_range:?}");
        }
    }
}
