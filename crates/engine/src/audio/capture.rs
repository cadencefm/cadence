//! Where a recording starts and ends. The song's punch points and the musician's own Stop both come
//! through here.
use super::shared::Shared;
use cadence_core::runtime::{AudioInputStatus, CaptureArmSpec, CapturePhase, CaptureSpan};
use std::sync::atomic::Ordering;

/// Stands for a recording that the musician started, in `capture_opened_frame`.
const NOT_BY_THE_SONG: u64 = u64::MAX;

impl Shared {
    /// Wait for the song to reach the punch-in, or start now without one.
    pub(super) fn arm_capture(&self, spec: CaptureArmSpec) {
        self.capture_phase
            .store(CapturePhase::Idle as u8, Ordering::Release);
        self.capture_spsc.reset_consumer_to_head();
        self.output.capture_end_step.store(0, Ordering::Release);
        self.capture_quantized
            .store(spec.quantized, Ordering::Relaxed);
        self.capture_punch_in_step
            .store(spec.punch_in_step, Ordering::Release);
        self.capture_has_punch_out
            .store(spec.punch_out_step.is_some(), Ordering::Release);
        self.capture_punch_out_step
            .store(spec.punch_out_step.unwrap_or(0), Ordering::Release);
        self.capture_latency_trim_ms
            .store(spec.latency_trim_ms.to_bits(), Ordering::Relaxed);
        self.output
            .capture_start_step
            .store(spec.punch_in_step, Ordering::Release);
        // The song can start the recording as soon as it is armed, so this comes last.
        self.capture_phase
            .store(CapturePhase::Armed as u8, Ordering::Release);
        if spec.quantized {
            self.refresh_monitoring_active();
        } else {
            let now = self.output.next_step.load(Ordering::Acquire);
            self.open_capture(now, None);
        }
    }

    /// Start an armed recording at `step`. `frame` is the song's frame count, when the song starts
    /// it.
    ///
    /// What the musician plays to the song arrives late by the round trip through the buffers and
    /// the mix. That delay is fixed here, so both ends of the recording move by the same amount.
    pub(super) fn open_capture(&self, step: u64, frame: Option<u64>) {
        let latency = self.read_input_telemetry().round_trip_latency_frames(
            self.read_health(),
            self.sample_rate.load(Ordering::Relaxed),
            f32::from_bits(self.capture_latency_trim_ms.load(Ordering::Relaxed)),
        );
        self.capture_tail_frames
            .store(latency.max(0) as u32, Ordering::Release);
        // A free recording has no beat to line up with, so it keeps everything it hears.
        let on_the_beat = self.capture_quantized.load(Ordering::Relaxed);
        self.output
            .capture_latency_frames
            .store(if on_the_beat { latency } else { 0 }, Ordering::Release);
        self.output
            .capture_length_frames
            .store(0, Ordering::Release);
        self.capture_opened_frame
            .store(frame.unwrap_or(NOT_BY_THE_SONG), Ordering::Release);
        self.output
            .capture_start_step
            .store(step, Ordering::Release);
        self.move_capture(CapturePhase::Armed, CapturePhase::Recording);
    }

    /// End a running recording at `end_step`, and collect what is still on its way in.
    ///
    /// `frame` is the song's frame count, when the song ends it. A recording that the song both
    /// starts and ends lasts exactly as long as the song played.
    pub(super) fn close_capture(&self, end_step: u64, frame: Option<u64>) {
        if self.capture_phase() != CapturePhase::Recording {
            return;
        }
        self.output
            .capture_end_step
            .store(end_step, Ordering::Release);
        let input = self.read_input_telemetry();
        let opened = self.capture_opened_frame.load(Ordering::Acquire);
        let started = (opened != NOT_BY_THE_SONG).then_some(opened);
        if let (Some(start), Some(end)) = (started, frame) {
            let output_rate = f64::from(self.sample_rate.load(Ordering::Relaxed).max(1));
            let at_input_rate = |frames: f64| frames * f64::from(input.sample_rate) / output_rate;
            let length = at_input_rate(end.wrapping_sub(start) as f64).round() as u64;
            self.output
                .capture_length_frames
                .store(length, Ordering::Release);
            // Input arrives in blocks, so up to a block from each side can fall outside the punch
            // points. Collect that much more and let the exact length cut it.
            let output_block = f64::from(self.output.buffer_frames.load(Ordering::Relaxed));
            let blocks = input.buffer_frames + at_input_rate(output_block).ceil() as u32;
            self.capture_tail_frames.fetch_add(blocks, Ordering::AcqRel);
        }
        let more_to_come = input.status == AudioInputStatus::Running
            && self.capture_tail_frames.load(Ordering::Acquire) > 0;
        self.move_capture(
            CapturePhase::Recording,
            match more_to_come {
                true => CapturePhase::Finishing,
                false => CapturePhase::Idle,
            },
        );
    }

    /// The song's frame count is starting over, as it does when the audio device changes. A running
    /// recording can't be measured by it any more, so it keeps everything it collects.
    pub(super) fn restart_capture_clock(&self) {
        self.capture_opened_frame
            .store(NOT_BY_THE_SONG, Ordering::Release);
    }

    pub(super) fn capture_phase(&self) -> CapturePhase {
        CapturePhase::from_u8(self.capture_phase.load(Ordering::Acquire))
    }

    pub(super) fn capture_span(&self) -> CaptureSpan {
        let length = self.output.capture_length_frames.load(Ordering::Acquire);
        CaptureSpan {
            latency: self.output.capture_latency_frames.load(Ordering::Acquire),
            length: (length > 0).then_some(length),
        }
    }

    /// Move on from `from`, unless someone else already has.
    fn move_capture(&self, from: CapturePhase, to: CapturePhase) {
        let _ = self.capture_phase.compare_exchange(
            from as u8,
            to as u8,
            Ordering::AcqRel,
            Ordering::Relaxed,
        );
        self.refresh_monitoring_active();
    }
}
