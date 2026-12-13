//! The transport opens and closes the gate. Only the input producer can
//! establish the rate and compensation of the frames crossing it.
use super::shared::{Shared, AUDIO_CAPTURE_CAPACITY, AUDIO_CAPTURE_MASK};
use anyhow::{ensure, Result};
use cadence_core::runtime::{
    AudioInputStatus, AudioInputTelemetry, CaptureArmSpec, CaptureClock, CapturePhase,
};
use std::sync::atomic::{
    AtomicBool, AtomicI32, AtomicU32, AtomicU64,
    Ordering::{Acquire, Relaxed, Release, SeqCst},
};

// One atomic transition binds the phase to a specific arm. A callback that
// observed the preceding recording cannot attach to a newly opened gate.
const PHASE_MASK: u64 = u8::MAX as u64;
const INTERRUPTED: u64 = 1 << 8;
const CANCELLED: u64 = 1 << 9;
const CLOCKED: u64 = 1 << 10;
const NEXT_ARM: u64 = 1 << 11;
const ARM_MASK: u64 = !(NEXT_ARM - 1);

fn phase_of(state: u64) -> CapturePhase {
    if state & (INTERRUPTED | CANCELLED) != 0 {
        CapturePhase::Idle
    } else {
        CapturePhase::from_u8(state as u8)
    }
}

#[derive(Default)]
pub(super) struct CaptureGate {
    state: AtomicU64,
    publishing: AtomicU32,
    quantized: AtomicBool,
    has_end: AtomicBool,
    punch_out: AtomicU64,
    trim_ms_bits: AtomicU32,
    start: AtomicU64,
    end: AtomicU64,
    rate: AtomicU32,
    trim: AtomicI32,
    tail: AtomicU32,
}

impl CaptureGate {
    pub(super) fn phase(&self) -> CapturePhase {
        self.visible_phase(self.state.load(SeqCst))
    }

    fn visible_phase(&self, state: u64) -> CapturePhase {
        let phase = phase_of(state);
        // While a callback owns an unpublished block or clock boundary, keep
        // the host draining and prevent another arm from reusing the slot.
        if phase == CapturePhase::Idle && self.publishing.load(SeqCst) != 0 {
            CapturePhase::Finishing
        } else {
            phase
        }
    }

    /// Claim the observed gate before changing its metadata. A late transport
    /// or error callback must never update a later recording's steps.
    fn transition(&self, state: u64, updated: u64, write: impl FnOnce()) -> bool {
        self.publishing.fetch_add(1, SeqCst);
        let changed = self
            .state
            .compare_exchange(state, updated, SeqCst, Relaxed)
            .is_ok();
        if changed {
            write();
        }
        self.publishing.fetch_sub(1, SeqCst);
        changed
    }

    pub(super) fn cancelled(&self) -> bool {
        self.state.load(Acquire) & CANCELLED != 0
    }

    fn clock(&self) -> Option<CaptureClock> {
        CaptureClock::new(self.rate.load(Acquire), self.trim.load(Relaxed) as isize)
    }

    fn spec(&self) -> CaptureArmSpec {
        CaptureArmSpec {
            quantized: self.quantized.load(Relaxed),
            punch_in_step: self.start.load(Relaxed),
            punch_out_step: self
                .has_end
                .load(Relaxed)
                .then(|| self.punch_out.load(Relaxed)),
            latency_trim_ms: f32::from_bits(self.trim_ms_bits.load(Relaxed)),
        }
    }
}

impl Shared {
    pub(super) fn arm_capture(&self, spec: CaptureArmSpec) -> Result<()> {
        let gate = &self.capture;
        let state = gate.state.load(SeqCst);
        ensure!(
            gate.visible_phase(state) == CapturePhase::Idle,
            "Audio capture is already active"
        );
        ensure!(
            state & CANCELLED != 0
                || self.capture_spsc.rx.read.load(Acquire)
                    == self.capture_spsc.tx.write.load(Acquire),
            "Drain the previous recording before arming another"
        );
        ensure!(
            self.input.status.load(Acquire) != AudioInputStatus::Failed as u8,
            "Audio input is unavailable"
        );
        self.capture_spsc.reset_consumer_to_head();
        gate.rate.store(0, Release);
        gate.tail.store(0, Relaxed);
        gate.trim_ms_bits
            .store(spec.latency_trim_ms.to_bits(), Relaxed);
        gate.quantized.store(spec.quantized, Relaxed);
        gate.has_end.store(spec.punch_out_step.is_some(), Relaxed);
        gate.punch_out
            .store(spec.punch_out_step.unwrap_or_default(), Relaxed);
        gate.end.store(0, Relaxed);
        let phase = if spec.quantized {
            gate.start.store(spec.punch_in_step, Relaxed);
            CapturePhase::Armed
        } else {
            gate.start
                .store(self.output.next_step.load(Acquire), Relaxed);
            CapturePhase::Recording
        };
        let generation = (state & ARM_MASK).wrapping_add(NEXT_ARM);
        gate.state.store(generation | phase as u64, SeqCst);
        // Cover a device error between preflight and publishing the gate.
        if self.input.status.load(Acquire) == AudioInputStatus::Failed as u8 {
            self.interrupt_capture();
        }
        self.refresh_monitoring_active();
        Ok(())
    }

    pub(super) fn capture_step(&self, step: u64) {
        let gate = &self.capture;
        let state = gate.state.load(Acquire);
        match phase_of(state) {
            CapturePhase::Armed if step >= gate.start.load(Relaxed) => {
                gate.transition(
                    state,
                    (state & !PHASE_MASK) | CapturePhase::Recording as u64,
                    || gate.start.store(step, Release),
                );
                self.refresh_monitoring_active();
            }
            CapturePhase::Recording
                if gate.has_end.load(Relaxed) && step >= gate.punch_out.load(Relaxed) =>
            {
                self.finish_capture(state, step);
            }
            CapturePhase::Armed
            | CapturePhase::Recording
            | CapturePhase::Finishing
            | CapturePhase::Idle => {}
        }
    }

    fn finish_capture(&self, state: u64, end: u64) {
        let gate = &self.capture;
        let finish = |observed: u64| {
            let next = if observed & CLOCKED != 0 && gate.tail.load(Acquire) > 0 {
                CapturePhase::Finishing
            } else {
                CapturePhase::Idle
            };
            gate.transition(observed, (observed & !PHASE_MASK) | next as u64, || {
                gate.end.store(end, Release)
            })
        };
        // If the first input block won the race, its tail is now authoritative.
        if !finish(state) && state & CLOCKED == 0 && gate.state.load(Acquire) == (state | CLOCKED) {
            finish(state | CLOCKED);
        }
        self.refresh_monitoring_active();
    }

    pub(super) fn finish_recording_at(&self, end: u64) {
        let state = self.capture.state.load(Acquire);
        if phase_of(state) == CapturePhase::Recording {
            self.finish_capture(state, end);
        }
    }

    pub(super) fn stop_capture(&self) -> CapturePhase {
        let gate = &self.capture;
        let state = gate.state.load(Acquire);
        if phase_of(state) == CapturePhase::Armed {
            gate.transition(state, state & !PHASE_MASK, || {});
        }
        // Punch-in may have won the transition from Armed.
        self.finish_recording_at(self.output.next_step.load(Acquire));
        self.refresh_monitoring_active();
        gate.phase()
    }

    /// A disconnect or rate change closes the gate without discarding the
    /// captured prefix, including any frames waiting for the host to drain.
    pub(super) fn interrupt_capture(&self) {
        self.interrupt_arm(self.capture.state.load(Acquire));
    }

    fn interrupt_arm(&self, observed: u64) {
        let gate = &self.capture;
        let mut state = observed;
        // Armed → Recording → first input block → Finishing. No other
        // transitions keep an arm live, so retries stay bounded on RT.
        const MAX_LIVE_STATES: usize = 4;
        for _ in 0..MAX_LIVE_STATES {
            if (state & ARM_MASK) != (observed & ARM_MASK) || phase_of(state) == CapturePhase::Idle
            {
                break;
            }
            if gate.transition(state, state | INTERRUPTED, || {
                if phase_of(state) == CapturePhase::Recording {
                    gate.end.store(self.output.next_step.load(Acquire), Release);
                }
            }) {
                self.refresh_monitoring_active();
                break;
            }
            state = gate.state.load(Acquire);
        }
    }

    pub(super) fn seal_capture(&self) {
        let gate = &self.capture;
        gate.tail.store(0, Release);
        gate.state.fetch_and(!PHASE_MASK, SeqCst);
        self.refresh_monitoring_active();
    }

    pub(super) fn cancel_capture(&self) {
        self.capture.state.fetch_or(CANCELLED, SeqCst);
        self.capture_spsc.reset_consumer_to_head();
        self.refresh_monitoring_active();
    }

    pub(super) fn capture_telemetry(&self, telemetry: &mut AudioInputTelemetry) {
        let gate = &self.capture;
        let state = gate.state.load(SeqCst);
        telemetry.capture_phase = gate.visible_phase(state);
        if state & CANCELLED == 0 {
            telemetry.capture_interrupted = state & INTERRUPTED != 0;
            telemetry.capture_start_step = gate.start.load(Acquire);
            telemetry.capture_end_step = gate.end.load(Acquire);
            if state & CLOCKED != 0 {
                telemetry.captured_frames = self.capture_spsc.tx.frames_written.load(Acquire);
                telemetry.dropped_frames = self.capture_spsc.tx.dropped.load(Relaxed);
                telemetry.capture_clock = gate.clock();
            }
        }
    }

    pub(super) fn begin_capture_block(&self, rate: u32, frames: u32) -> Option<CaptureBlock<'_>> {
        let gate = &self.capture;
        let mut state = gate.state.load(Acquire);
        let phase = phase_of(state);
        if !matches!(phase, CapturePhase::Recording | CapturePhase::Finishing) {
            return None;
        }
        // The input stream is the sole producer. Pair this announcement and
        // recheck with the control thread's seal and final-drain check.
        gate.publishing.fetch_add(1, SeqCst);
        if gate.state.load(SeqCst) != state {
            gate.publishing.fetch_sub(1, SeqCst);
            return None;
        }
        if state & CLOCKED == 0 {
            let input = AudioInputTelemetry {
                sample_rate: rate,
                buffer_frames: frames,
                ..AudioInputTelemetry::default()
            };
            let Some(clock) =
                gate.spec()
                    .clock(input, self.read_health(), self.sample_rate.load(Acquire))
            else {
                self.interrupt_arm(state);
                gate.publishing.fetch_sub(1, SeqCst);
                return None;
            };
            gate.trim.store(clock.trim_frames() as i32, Relaxed);
            gate.tail.store(clock.tail_frames(), Release);
            gate.rate.store(clock.sample_rate(), Release);
            // Stop must either see the complete clock or reject this block
            // before it can append a single frame.
            if gate
                .state
                .compare_exchange(state, state | CLOCKED, SeqCst, Relaxed)
                .is_err()
            {
                gate.publishing.fetch_sub(1, SeqCst);
                return None;
            }
            state |= CLOCKED;
        } else if gate.rate.load(Acquire) != rate {
            self.interrupt_arm(state);
            gate.publishing.fetch_sub(1, SeqCst);
            return None;
        }
        let write = self.capture_spsc.tx.write.load(Relaxed);
        Some(CaptureBlock {
            shared: self,
            state,
            tail: (phase == CapturePhase::Finishing).then(|| gate.tail.load(Acquire)),
            write,
            read: self.capture_spsc.rx.read.load(Acquire),
            written: 0,
            dropped: 0,
        })
    }
}

/// One input callback publishes the frame cursor once, after writing its block.
pub(super) struct CaptureBlock<'a> {
    shared: &'a Shared,
    state: u64,
    tail: Option<u32>,
    write: u64,
    read: u64,
    written: u64,
    dropped: u64,
}

impl CaptureBlock<'_> {
    pub(super) fn push(&mut self, frame: [f32; 2]) {
        if let Some(remaining) = &mut self.tail {
            if *remaining == 0 {
                return;
            }
            *remaining -= 1;
        }
        if self.write.wrapping_sub(self.read) < AUDIO_CAPTURE_CAPACITY as u64 {
            let slot = (self.write as usize) & AUDIO_CAPTURE_MASK;
            self.shared.capture_ring[slot][0].store(frame[0].to_bits(), Relaxed);
            self.shared.capture_ring[slot][1].store(frame[1].to_bits(), Relaxed);
            self.write = self.write.wrapping_add(1);
            self.written += 1;
        } else {
            self.dropped += 1;
        }
    }
}

impl Drop for CaptureBlock<'_> {
    fn drop(&mut self) {
        let gate = &self.shared.capture;
        let tx = &self.shared.capture_spsc.tx;
        if !gate.cancelled() {
            if self.written > 0 {
                tx.write.store(self.write, Release);
                tx.frames_written.fetch_add(self.written, Release);
            }
            if self.dropped > 0 {
                tx.dropped.fetch_add(self.dropped, Relaxed);
            }
            if let Some(remaining) = self.tail {
                gate.tail.store(remaining, Release);
                if remaining == 0 {
                    gate.transition(self.state, self.state & !PHASE_MASK, || {});
                }
            }
        }
        gate.publishing.fetch_sub(1, SeqCst);
        if gate.phase() == CapturePhase::Idle {
            self.shared.refresh_monitoring_active();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::input::{process_input_slice, InputMeterState};
    use crate::audio::AudioRuntime;
    use cadence_core::material::Project;
    use cadence_core::runtime::{
        AudioErrorCode, AudioInputMode, AudioInputRequest, AudioStreamRequest, InputMonitorMode,
    };

    fn arm(quantized: bool) -> CaptureArmSpec {
        CaptureArmSpec {
            quantized,
            punch_in_step: 8,
            punch_out_step: None,
            latency_trim_ms: 5.0,
        }
    }

    #[test]
    fn first_input_block_sets_both_latency_boundaries_even_when_buffer_sizes_change() {
        let shared = Shared::new_arc();
        shared.sample_rate.store(96_000, Release);
        shared.output.buffer_frames.store(960, Release);
        shared.output.pdc_latency_frames.store(480, Release);
        let mut meter = InputMeterState::new(48_000);
        shared.arm_capture(arm(true)).unwrap();
        process_input_slice(&mut meter, &shared, &[0.2; 32], 1, 48_000);
        assert!(shared.read_input_telemetry().capture_clock.is_none());
        shared.capture_step(8);
        process_input_slice(&mut meter, &shared, &[0.4; 441], 1, 44_100);
        let clock = shared.read_input_telemetry().capture_clock.unwrap();
        assert_eq!(clock.sample_rate(), 44_100);
        assert_eq!(clock.trim_frames(), 1323);
        shared.output.pdc_latency_frames.store(0, Release);
        process_input_slice(&mut meter, &shared, &[0.6; 256], 1, 44_100);
        assert_eq!(shared.stop_capture(), CapturePhase::Finishing);
        process_input_slice(&mut meter, &shared, &[0.8; 1500], 1, 44_100);
        let sealed = shared.read_input_telemetry();
        assert_eq!(sealed.capture_phase, CapturePhase::Idle);
        assert_eq!(sealed.capture_clock, Some(clock));
        assert_eq!(sealed.captured_frames, 441 + 256 + 1323);
        assert!(!sealed.capture_interrupted);
    }

    #[test]
    fn capture_stop_overlapping_the_first_block_honors_its_latency_tail() {
        let shared = Shared::new_arc();
        shared.arm_capture(arm(true)).unwrap();
        shared.capture_step(8);
        let before_first_block = shared.capture.state.load(Acquire);
        let mut input = shared.begin_capture_block(48_000, 1).unwrap();
        input.push([0.1, 0.1]);
        // Stop began before the input thread published its first clock.
        shared.finish_capture(before_first_block, 9);
        drop(input);
        let finishing = shared.read_input_telemetry();
        assert_eq!(finishing.capture_phase, CapturePhase::Finishing);
        let tail = finishing.capture_clock.unwrap().tail_frames() as usize;
        assert_eq!(tail, 241);
        let mut input = shared.begin_capture_block(48_000, 512).unwrap();
        for _ in 0..512 {
            input.push([0.3, 0.3]);
        }
        drop(input);
        let sealed = shared.read_input_telemetry();
        assert_eq!(sealed.capture_phase, CapturePhase::Idle);
        assert_eq!(sealed.captured_frames, (tail + 1) as u64);
        assert_eq!(sealed.capture_end_step, 9);
    }

    #[test]
    fn capture_rejects_an_unknown_producer_rate_without_using_the_output_clock() {
        let mut rt =
            AudioRuntime::start_with_samples(Project::empty().compile().unwrap(), Vec::new(), true)
                .unwrap();
        rt.arm_capture(arm(false)).unwrap();
        rt.inject_input_frames(&[[0.5, 0.5]; 3], 0);
        let input = rt.input_telemetry();
        assert_eq!(input.capture_phase, CapturePhase::Idle);
        assert!(input.capture_interrupted);
        assert_eq!(input.captured_frames, 0);
        assert_eq!(input.capture_clock, None);
        assert_eq!(rt.discard_capture_remainder(), 0);
    }

    #[test]
    fn capture_stops_before_a_new_rate_and_preserves_unread_frames() {
        let score = Project::empty().compile().unwrap();
        let mut rt = AudioRuntime::start_with_samples(score.clone(), Vec::new(), true).unwrap();
        let input = AudioInputRequest {
            input_device: Some("Test".into()),
            ..Default::default()
        };
        rt.configure_input(input.clone()).unwrap();
        rt.arm_capture(arm(false)).unwrap();
        rt.inject_input_frames(&[[0.25, -0.25]; 12], 44_100);
        let monitor = AudioInputRequest {
            monitor: InputMonitorMode::On,
            ..input
        };
        rt.configure_input(monitor.clone()).unwrap();
        assert!(rt.input_telemetry().monitoring);
        assert!(rt
            .configure_input(AudioInputRequest {
                mode: AudioInputMode::MonoLeft,
                ..monitor
            })
            .is_err());
        assert!(rt.configure_input(AudioInputRequest::default()).is_err());
        assert!(rt
            .reconfigure_device(score, Vec::new(), AudioStreamRequest::default())
            .is_err());
        assert_eq!(rt.input_telemetry().mode, AudioInputMode::Stereo);

        rt.inject_input_frames(&[[0.8, 0.8]; 9], 96_000);
        let sealed = rt.input_telemetry();
        assert_eq!(sealed.capture_phase, CapturePhase::Idle);
        assert!(sealed.capture_interrupted);
        assert_eq!(sealed.sample_rate, 96_000);
        assert_eq!(sealed.capture_rate(), 44_100);
        assert_eq!(sealed.capture_clock.unwrap().trim_frames(), 0);
        assert_eq!(sealed.captured_frames, 12);
        assert!(rt.arm_capture(arm(false)).is_err());
        let mut captured = Vec::new();
        assert_eq!(rt.drain_capture_frames(&mut captured, 9), (9, 0));
        assert_eq!(captured, vec![[0.25, -0.25]; 9]);
        assert_eq!(rt.discard_capture_remainder(), 3);
        assert_eq!(rt.discard_capture_remainder(), 0);
        assert_eq!(rt.input_telemetry().capture_clock, sealed.capture_clock);
        rt.arm_capture(arm(false)).unwrap();
        rt.inject_input_frames(&[[0.5, 0.5]; 3], 96_000);
        assert_eq!(rt.stop_capture(), CapturePhase::Idle);
        assert_eq!(
            rt.input_telemetry().capture_clock.unwrap().sample_rate(),
            96_000
        );
        assert!(!rt.input_telemetry().capture_interrupted);
        assert_eq!(rt.drain_capture_frames(&mut captured, 10), (3, 0));
    }

    #[test]
    fn disconnect_seals_the_produced_prefix_and_releases_an_untriggered_arm() {
        let shared = Shared::new_arc();
        shared.arm_capture(arm(true)).unwrap();
        assert_eq!(shared.stop_capture(), CapturePhase::Idle);
        assert!(shared.read_input_telemetry().capture_clock.is_none());
        shared.arm_capture(arm(true)).unwrap();
        shared.fail_input(AudioErrorCode::DeviceUnavailable);
        let lost = shared.read_input_telemetry();
        assert!(lost.capture_interrupted);
        assert_eq!(lost.capture_phase, CapturePhase::Idle);
        assert_eq!(lost.captured_frames, 0);
        assert!(lost.capture_clock.is_none());
        assert!(shared.arm_capture(arm(false)).is_err());

        shared.reset_input_stream_state();
        shared.arm_capture(arm(false)).unwrap();
        let mut block = shared.begin_capture_block(44_100, 1).unwrap();
        block.push([0.25, 0.25]);
        shared.fail_input(AudioErrorCode::DeviceUnavailable);
        assert_eq!(shared.capture.phase(), CapturePhase::Finishing);
        assert!(shared.arm_capture(arm(false)).is_err());
        drop(block);
        shared.reset_input_stream_state();
        let sealed = shared.read_input_telemetry();
        assert_eq!(sealed.capture_phase, CapturePhase::Idle);
        assert!(sealed.capture_interrupted);
        assert_eq!(sealed.captured_frames, 1);
        assert_eq!(sealed.sample_rate, 0);
        assert_eq!(sealed.capture_rate(), 44_100);
    }

    #[test]
    fn a_late_capture_callback_cannot_close_or_relabel_a_new_arm() {
        let shared = Shared::new_arc();
        shared.arm_capture(arm(false)).unwrap();
        let old = shared.capture.state.load(Acquire);
        let mut block = shared.begin_capture_block(44_100, 1).unwrap();
        block.push([0.5, 0.5]);
        shared.cancel_capture();
        assert!(shared.arm_capture(arm(false)).is_err());
        drop(block);
        shared.arm_capture(arm(true)).unwrap();
        shared.capture_step(9);
        shared.finish_capture(old, 41);
        shared.interrupt_arm(old);
        let current = shared.read_input_telemetry();
        assert_eq!(current.capture_phase, CapturePhase::Recording);
        assert_eq!(current.capture_start_step, 9);
        assert_eq!(current.capture_end_step, 0);
        assert!(!current.capture_interrupted);
        assert_eq!(current.captured_frames, 0);
        assert!(current.capture_clock.is_none());
        let mut block = shared.begin_capture_block(48_000, 2).unwrap();
        block.push([0.25, 0.25]);
        shared.seal_capture();
        assert_eq!(shared.capture.phase(), CapturePhase::Finishing);
        drop(block);
        let sealed = shared.read_input_telemetry();
        assert_eq!(sealed.capture_clock.unwrap().sample_rate(), 48_000);
        assert_eq!(sealed.captured_frames, 1);
        assert_eq!(sealed.capture_phase, CapturePhase::Idle);
    }
}
