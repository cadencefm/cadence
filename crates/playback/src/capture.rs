//! Recording audio input: the phases of a capture, when it is armed, its clock and its telemetry.
use crate::device::{
    AudioHealth, AudioInputMode, AudioInputStatus, InputMonitorMode, MAX_AUDIO_SAMPLE_RATE,
    MIN_AUDIO_SAMPLE_RATE,
};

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
    /// Manual adjustment for a synchronized recording, applied on the input clock.
    pub latency_trim_ms: f32,
}

impl CaptureArmSpec {
    /// Resolve the clock once, using the first block that actually produces
    /// captured frames. Free recording keeps the full input without padding.
    pub fn clock(
        self,
        input: AudioInputTelemetry,
        output: AudioHealth,
        output_rate: u32,
    ) -> Option<CaptureClock> {
        let trim = if self.quantized {
            input.round_trip_latency_frames(output, output_rate, self.latency_trim_ms)
        } else {
            0
        };
        CaptureClock::new(input.sample_rate, trim)
    }
}

/// Immutable timing of one captured stream. A positive trim uses exactly
/// the same number of extra input frames at punch-out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureClock {
    sample_rate: u32,
    trim_frames: i32,
}

impl CaptureClock {
    pub fn new(sample_rate: u32, trim_frames: isize) -> Option<Self> {
        if !(MIN_AUDIO_SAMPLE_RATE..=MAX_AUDIO_SAMPLE_RATE).contains(&sample_rate) {
            return None;
        }
        // Bound both padding and post-punch capture to one second.
        let limit = sample_rate as isize;
        Some(Self {
            sample_rate,
            trim_frames: trim_frames.clamp(-limit, limit) as i32,
        })
    }

    pub const fn sample_rate(self) -> u32 {
        self.sample_rate
    }

    pub const fn trim_frames(self) -> isize {
        self.trim_frames as isize
    }

    pub fn tail_frames(self) -> u32 {
        self.trim_frames.max(0) as u32
    }

    pub fn duration_seconds(self, frames: u64) -> f64 {
        input_duration_seconds(frames, self.sample_rate)
    }
}

/// Elapsed input time. Without a producing clock there is no measured duration.
pub fn input_duration_seconds(frames: u64, input_sample_rate: u32) -> f64 {
    if input_sample_rate == 0 {
        0.0
    } else {
        frames as f64 / f64::from(input_sample_rate)
    }
}

/// Lock-free live audio input metering, monitoring, and capture gate telemetry
/// published on [`AudioSnapshot`](crate::snapshot::AudioSnapshot).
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
    /// Latched before the first captured frame and retained after sealing.
    pub capture_clock: Option<CaptureClock>,
    /// The stream stopped or changed rate before the requested capture ended.
    pub capture_interrupted: bool,
    pub capture_start_step: u64,
    pub capture_end_step: u64,
    pub captured_frames: u64,
    pub dropped_frames: u64,
}

impl AudioInputTelemetry {
    /// Capture duration follows the original input, even after device loss.
    pub fn capture_rate(self) -> u32 {
        self.capture_clock
            .map_or(self.sample_rate, CaptureClock::sample_rate)
    }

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
    ) -> isize {
        let Some(ms) = self.round_trip_latency_ms(output_health, output_sample_rate, trim_ms)
        else {
            return 0;
        };
        (f64::from(ms) * f64::from(self.sample_rate) / 1000.0).round() as isize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_clock_uses_the_producer_rate_for_tail_trim_and_duration() {
        let spec = CaptureArmSpec {
            quantized: true,
            punch_in_step: 0,
            punch_out_step: None,
            latency_trim_ms: 5.0,
        };
        let input = AudioInputTelemetry {
            sample_rate: 44_100,
            buffer_frames: 441,
            ..Default::default()
        };
        let output = AudioHealth {
            buffer_frames: 960,
            pdc_latency_frames: 480,
            ..Default::default()
        };
        let clock = spec.clock(input, output, 96_000).unwrap();
        assert_eq!(clock.trim_frames(), 1323);
        assert_eq!(clock.tail_frames(), 1323);
        assert_eq!(clock.duration_seconds(44_100), 1.0);
        let free = CaptureArmSpec {
            quantized: false,
            ..spec
        };
        assert_eq!(free.clock(input, output, 96_000).unwrap().trim_frames(), 0);
        let early = CaptureArmSpec {
            latency_trim_ms: -35.0,
            ..spec
        };
        let clock = early.clock(input, output, 96_000).unwrap();
        assert_eq!(clock.trim_frames(), -441);
        assert_eq!(clock.tail_frames(), 0);
        assert_eq!(
            CaptureClock::new(48_000, isize::MIN).unwrap().trim_frames(),
            -48_000
        );
        assert!(spec
            .clock(AudioInputTelemetry::default(), output, 96_000)
            .is_none());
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
                .round() as isize;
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
}
