//! Sample-clock real-time audio engine coordinating lock-free control/score
//! publication, step scheduling, voice pool rendering, mixing, and telemetry.
mod offline;

use super::input::InputMonitorDrain;
use super::scheduler::{Departure, StepAction, StepScheduler};
use super::shared::*;
use super::voice_pool::{LiveNote, VoiceBlockOut, VoicePool, ZoneTriggerCtx};
#[cfg(test)]
use super::voices::Voice;
use super::*;
use crate::mix_engine::{MixerEngine, StripTime};
use cadence_core::dsp::{
    control_stride_mask, one_pole_decay_ms, stereo_mid_f32, AUDIO_SUB_BLOCK_FRAMES,
    TAIL_SILENCE_FLOOR_F32,
};
use cadence_core::mixer::{RackRef, RackRole, MAX_EFFECT_DEVICES, MAX_RACKS};
use cadence_core::runtime::{
    sort_sample_bank, AudioInputStatus, CapturePhase, RackActivityTelemetry,
};
use cadence_core::score::{ParamLock, ScoreEvent, ScoreWindow};
use std::sync::atomic::{fence, Ordering};
use std::sync::Arc;

/// Target generator, effect and sustained voice control cadence (`750 Hz`:
/// `64` frames @ 44.1/48 kHz, `128` @ 96 kHz, `256` @ 192 kHz).
const CONTROL_TARGET_HZ: f64 = 750.0;
/// Target live mixer meter seqlock publication cadence (`187.5 Hz`:
/// `256` frames @ 44.1/48 kHz, `512` @ 96 kHz, `1024` @ 192 kHz).
const METER_PUBLISH_TARGET_HZ: f64 = 187.5;

/// Ballistic decay time constant (`180 ms`) for watched Patchbay module/cable activity peaks.
const RACK_ACTIVITY_DECAY_MS: f32 = 180.0;

/// Construct a [`ZoneTriggerCtx`] borrowing only read-only fields of `Engine`
/// so callers can simultaneously borrow `voice_pool`, `scheduler`, or `mixer` mutably.
macro_rules! trigger_ctx {
    ($this:expr) => {
        ZoneTriggerCtx {
            project: &$this.project,
            samples: &$this.samples,
            sample_rate: $this.sample_rate,
            bpm: $this.active_bpm,
            rendered_frames: $this.rendered_frames,
            position: $this.transport_position(),
        }
    };
}

pub(super) struct Engine {
    project: Box<ScoreWindow>,
    publication: Box<ProjectPublication>,
    project_generation: u64,
    samples: Box<SampleBank>,
    audition: Box<Option<AuditionRequest>>,
    audition_pending: bool,
    shared: Arc<Shared>,
    sample_rate: f64,
    active_bpm: f64,
    voice_pool: VoicePool,
    voice_block: Box<VoiceBlockOut>,
    scheduler: StepScheduler,
    control_counter: u32,
    control_mask: u32,
    mixer: Box<MixerEngine>,
    rendered_frames: u64,
    play_step: u64,
    wave_counter: u32,
    wave_mask: u32,
    wave_peak: f32,
    track_wave_peak: [f32; MAX_RACKS],
    meter_counter: u32,
    meter_mask: u32,
    audition_serial: u32,
    poll_events: Box<[LiveEvent]>,
    monitor_drain: InputMonitorDrain,
    rack_activity: Box<RackActivityTelemetry>,
    rack_activity_decay: f32,
}

/// Resolve the initial transport step when rebuilding [`Engine`] across an audio
/// device, sample-rate, or buffer-size reconfiguration: preserve the live transport
/// cursor whenever it lies inside `project.live_window`, or fall back cleanly to
/// `window.start` so the rebuilt engine never starts in a dead zone before the ring.
#[cfg(any(feature = "audio", test))]
#[inline]
pub(super) fn resolve_reconfigure_start_step(project: &ScoreWindow, preserved_step: u64) -> u64 {
    match project.live_window {
        Some(window) if !window.contains(preserved_step) => window.start,
        _ => preserved_step,
    }
}

impl Engine {
    pub(super) fn new(
        project: ScoreWindow,
        samples: SampleBank,
        sample_rate: u32,
        shared: Arc<Shared>,
    ) -> Self {
        Self::new_at_step(project, samples, sample_rate, 0, shared)
    }

    pub(super) fn new_at_step(
        project: ScoreWindow,
        mut samples: SampleBank,
        sample_rate: u32,
        start_step: u64,
        shared: Arc<Shared>,
    ) -> Self {
        sort_sample_bank(&mut samples);
        let mixer = MixerEngine::new(&project, sample_rate);
        shared.publish_input_tracks(&project);
        shared.sample_rate.store(sample_rate, Ordering::Release);
        shared.sync_prepared_effects(&project, sample_rate);
        shared.output.pdc_latency_frames.store(
            mixer.total_output_latency_frames().min(u32::MAX as usize) as u32,
            Ordering::Release,
        );
        let sr = f64::from(sample_rate);
        let initial_bpm = bpm_for_step(&project, start_step);
        shared
            .output
            .active_bpm_bits
            .store(initial_bpm.to_bits(), Ordering::Release);
        let project_generation = shared.input_generation.load(Ordering::Acquire);
        let mut engine = Self {
            project: Box::new(project),
            publication: Box::new(ProjectPublication {
                project: None,
                samples: None,
                prepared_effects: Vec::new(),
                retired_effects: Vec::with_capacity(MAX_EFFECT_DEVICES),
                generation: project_generation,
            }),
            project_generation,
            samples: Box::new(samples),
            audition: Box::new(None),
            audition_pending: false,
            shared,
            sample_rate: sr,
            active_bpm: initial_bpm,
            voice_pool: VoicePool::new(sr),
            voice_block: VoiceBlockOut::new_boxed(),
            scheduler: StepScheduler::new(sr),
            control_counter: 0,
            control_mask: control_stride_mask(sr, CONTROL_TARGET_HZ),
            mixer,
            rendered_frames: 0,
            play_step: start_step,
            wave_counter: 0,
            wave_mask: control_stride_mask(sr, WAVE_DOWNSAMPLE_TARGET_HZ),
            wave_peak: 0.0,
            track_wave_peak: [0.0; MAX_RACKS],
            meter_counter: 0,
            meter_mask: control_stride_mask(sr, METER_PUBLISH_TARGET_HZ),
            audition_serial: 0,
            poll_events: vec![LiveEvent::default(); MAILBOXES + TRANSPORT_MAILBOXES + 1]
                .into_boxed_slice(),
            monitor_drain: InputMonitorDrain::new(),
            rack_activity: Box::new(RackActivityTelemetry::default()),
            rack_activity_decay: one_pole_decay_ms(RACK_ACTIVITY_DECAY_MS, sr) as f32,
        };
        if start_step > 0 {
            engine.scheduler.seek(start_step);
        }
        engine
            .shared
            .output
            .step_position
            .store(pack_step_position(start_step, 0.0), Ordering::Release);
        engine
            .shared
            .output
            .next_step
            .store(start_step, Ordering::Release);
        engine.publish_scope_tracks(true);
        engine.publish_mixer_meters();
        engine.update_control_block(false);
        engine.mixer.snap_smoothers();
        engine.control_counter = 0;
        engine
    }

    #[cfg(test)]
    #[inline]
    pub(super) fn voices(&self) -> &[Voice] {
        self.voice_pool.voices()
    }

    #[cfg(test)]
    #[inline]
    pub(super) fn set_disable_sleep(&mut self, disable: bool) {
        self.mixer.set_disable_sleep(disable);
    }

    #[cfg(test)]
    #[inline]
    pub(super) fn voice_pool_release_all_for_test(&mut self) {
        self.voice_pool.clear_all();
    }

    #[inline]
    pub(super) fn play_step(&self) -> u64 {
        self.play_step
    }

    #[inline]
    fn current_tempo_step(&self) -> u64 {
        if self.scheduler.is_step_due() {
            self.play_step
        } else {
            self.scheduler.last_abs_step()
        }
    }

    #[inline]
    fn set_active_bpm(&mut self, bpm: f64) {
        if (bpm - self.active_bpm).abs() > 1e-9 || !self.active_bpm.is_finite() {
            self.active_bpm = bpm;
            self.shared
                .output
                .active_bpm_bits
                .store(bpm.to_bits(), Ordering::Release);
        }
    }

    #[inline]
    pub(super) fn rack_activity_snapshot(&self) -> RackActivityTelemetry {
        *self.rack_activity
    }

    /// Stage a score (and optional per-segment sample bank) update into the lock-free
    /// publication slot for the current generation.
    pub(super) fn publish_score_update(&self, score: ScoreWindow, samples: Option<SampleBank>) {
        let prepared_effects = self.shared.prepare_effects(&score, false);
        self.shared.project_slot.publish_merged(
            ProjectPublication {
                project: Some(Box::new(score)),
                samples: samples.map(Box::new),
                prepared_effects,
                retired_effects: Vec::with_capacity(MAX_EFFECT_DEVICES),
                generation: self.project_generation,
            },
            ProjectPublication::merge_from_previous,
        );
    }

    /// Collect whole-render Rack and chain effect telemetry against the active score.
    pub(super) fn collect_render_telemetry(
        &self,
    ) -> (Vec<RenderRackReport>, Vec<RenderEffectReport>) {
        let racks = self
            .mixer
            .render_rack_meters()
            .map(|(meter, non_finite)| {
                let role = self
                    .project
                    .rack_ref(meter.rack)
                    .map_or(RackRole::Master, |r| r.role());
                RenderRackReport {
                    rack: meter.rack,
                    role,
                    name: self
                        .project
                        .rack_name(meter.rack)
                        .unwrap_or("Unknown")
                        .into(),
                    input_peak_hold: meter.input_peak_hold,
                    output_peak_hold: meter.output_peak_hold,
                    output_rms: meter.output_rms,
                    stereo_correlation: meter.stereo_correlation,
                    hot: meter.hot,
                    non_finite,
                    clipped: meter.clipped,
                }
            })
            .collect();
        let effects = self
            .mixer
            .render_effect_stats()
            .filter_map(|(device_id, max_gr_db, avg_gr_db)| {
                let (rack, device) = self.project.find_device(device_id)?;
                Some(RenderEffectReport {
                    device_id,
                    rack,
                    kind: device.kind,
                    max_gr_db,
                    avg_gr_db,
                })
            })
            .collect();
        (racks, effects)
    }

    fn commit_pending(&mut self) {
        if self.shared.project_slot.commit_into(&mut self.publication) {
            let Some(project) = self.publication.project.take() else {
                return;
            };
            self.publication.project = Some(std::mem::replace(&mut self.project, project));
            if let Some(samples) = self.publication.samples.take() {
                self.publication.samples = Some(std::mem::replace(&mut self.samples, samples));
            }
            let boundary = self.project_generation != self.publication.generation;
            self.mixer.adopt_prepared(
                &self.project,
                boundary,
                &mut self.publication.prepared_effects,
                &mut self.publication.retired_effects,
            );
            self.shared.output.pdc_latency_frames.store(
                self.mixer
                    .total_output_latency_frames()
                    .min(u32::MAX as usize) as u32,
                Ordering::Release,
            );
            if boundary {
                self.project_generation = self.publication.generation;
                self.voice_pool.clear_all();
                self.voice_pool.clear_held_notes();
                self.scheduler.clear_pending();
                self.shared
                    .output
                    .audition_active
                    .store(false, Ordering::Release);
            }
            self.scheduler.remap_tracks(&self.project);
            self.voice_pool.remap_tracks(&self.project);
            self.set_active_bpm(bpm_for_step(&self.project, self.current_tempo_step()));
            self.publish_scope_tracks(boundary);
            self.publish_mixer_meters();
            self.control_counter = 0;
        }
    }

    fn publish_mixer_meters(&self) {
        // Explicit Release fence after opening odd increment ensures weak-memory readers
        // never observe torn payload writes ahead of the generation bump.
        self.shared
            .output
            .mixer_meter_generation
            .fetch_add(1, Ordering::Relaxed);
        fence(Ordering::Release);
        let mut count = 0;
        for (slot, meter) in self.shared.mixer_meters.iter().zip(self.mixer.meters()) {
            slot.write(meter);
            count += 1;
        }
        for slot in &self.shared.mixer_meters[count..] {
            slot.kind.store(0, Ordering::Relaxed);
        }
        let mut fx_count = 0;
        for (slot, meter) in self
            .shared
            .effect_meters
            .iter()
            .zip(self.mixer.effect_meters())
        {
            slot.write(meter);
            fx_count += 1;
        }
        for slot in &self.shared.effect_meters[fx_count..] {
            slot.clear();
        }
        self.shared.rack_activity.write(&self.rack_activity);
        self.shared
            .output
            .mixer_meter_generation
            .fetch_add(1, Ordering::Release);
    }

    fn publish_scope_tracks(&mut self, boundary: bool) {
        let previous_count = self.shared.output.track_count.load(Ordering::Relaxed);
        self.shared
            .output
            .scope_generation
            .fetch_add(1, Ordering::Relaxed);
        fence(Ordering::Release);
        if boundary {
            self.shared
                .output
                .track_wave_write
                .store(0, Ordering::Relaxed);
            self.track_wave_peak.fill(0.0);
        }
        let count = self.project.racks.len().min(MAX_RACKS);
        for index in 0..count.max(previous_count).min(MAX_RACKS) {
            let id = self.project.racks.get(index).map_or(0, |sr| sr.rack.id);
            if boundary
                || index >= previous_count
                || index >= count
                || self.shared.track_ids[index].load(Ordering::Relaxed) != id
            {
                self.track_wave_peak[index] = 0.0;
                for sample in &self.shared.track_waveform[index] {
                    sample.store(0.0_f32.to_bits(), Ordering::Relaxed);
                }
            }
            self.shared.track_ids[index].store(id, Ordering::Relaxed);
        }
        self.shared
            .output
            .track_count
            .store(count, Ordering::Release);
        self.shared
            .output
            .scope_generation
            .fetch_add(1, Ordering::Release);
    }

    /// Strictly RT-safe, zero-allocation emergency silence: clears active voices,
    /// steal fades, held notes, pending sub-step events, oscilloscope rings, audition
    /// state, and mixer FX tails/meters so ringing voices and reverbs/delays stop
    /// burning CPU immediately and scopes drop cleanly to zero.
    pub(super) fn silence_in_place(&mut self) {
        self.silence_in_place_up_to(None);
    }

    fn silence_in_place_up_to(&mut self, max_sequence: Option<u64>) {
        self.voice_pool.clear_all();
        self.voice_pool.clear_held_notes();
        self.scheduler.clear_pending();
        self.mixer.reset();
        self.monitor_drain.reset();
        match max_sequence {
            Some(seq) => {
                if self
                    .audition
                    .as_ref()
                    .as_ref()
                    .is_none_or(|req| req.sequence <= seq)
                {
                    self.audition_pending = false;
                }
                self.shared.clear_audition_state_up_to(seq);
            }
            None => {
                self.audition_pending = false;
                self.shared.clear_audition_state();
            }
        }
        self.wave_peak = 0.0;
        self.track_wave_peak.fill(0.0);
        for sample in self.shared.waveform.iter() {
            sample.store(0.0_f32.to_bits(), Ordering::Relaxed);
        }
        self.shared.output.wave_write.store(0, Ordering::Release);
        self.shared
            .output
            .scope_generation
            .fetch_add(1, Ordering::Relaxed);
        fence(Ordering::Release);
        for track in self.shared.track_waveform.iter() {
            for sample in track {
                sample.store(0.0_f32.to_bits(), Ordering::Relaxed);
            }
        }
        self.shared
            .output
            .track_wave_write
            .store(0, Ordering::Relaxed);
        self.shared
            .output
            .scope_generation
            .fetch_add(1, Ordering::Release);
        self.shared
            .output
            .peak
            .store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.shared
            .output
            .peak_left
            .store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.shared
            .output
            .peak_right
            .store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.clear_rack_activity_peaks();
        self.publish_mixer_meters();
    }

    #[inline]
    fn clear_rack_activity_peaks(&mut self) {
        if self.rack_activity.is_active() {
            *self.rack_activity = RackActivityTelemetry::for_zone(
                self.rack_activity.rack_id,
                self.rack_activity.zone_id,
            );
        }
    }

    fn hard_reset(&mut self, start_step: u64, sequence: u64) {
        self.shared.playing.store(false, Ordering::Release);
        self.shared.clear_overload_latch();
        self.play_step = start_step;
        self.scheduler.reset(start_step);
        self.set_active_bpm(bpm_for_step(&self.project, start_step));
        self.control_counter = 0;
        self.silence_in_place_up_to(Some(sequence));
        self.shared
            .output
            .step_position
            .store(pack_step_position(start_step, 0.0), Ordering::Release);
        self.shared
            .output
            .next_step
            .store(start_step, Ordering::Release);
    }

    /// Seek to `step` without killing ringing voices or effect tails.
    pub(super) fn seek_to_step(&mut self, step: u64) {
        self.play_step = step;
        self.scheduler.seek(step);
        self.set_active_bpm(bpm_for_step(&self.project, step));
        self.control_counter = 0;
        self.shared
            .output
            .step_position
            .store(pack_step_position(step, 0.0), Ordering::Release);
        self.shared.output.next_step.store(step, Ordering::Release);
    }

    /// The song leaves the place it was playing. The samples it was feeding end there and their
    /// tails ring. A loop or a jump lets a sample ring through when it is over within the passage
    /// that ends there, as a drum hit is, so nothing longer can pile up or play over what follows.
    /// Every stop, jump and cue comes through here, whatever made it.
    fn leave_song_position(&mut self, departure: Departure) {
        let ring_through = match departure {
            Departure::Away => None,
            Departure::Onward { passage } => {
                Some(passage as f64 * step_seconds_for_bpm(self.active_bpm) * self.sample_rate)
            }
        };
        self.voice_pool
            .end_transport_recordings(&self.samples, ring_through);
    }

    fn stop_playing(&mut self) {
        self.leave_song_position(Departure::Away);
        self.shared.playing.store(false, Ordering::Release);
    }

    fn apply_transport(&mut self, intent: TransportIntent, sequence: u64) {
        match intent {
            TransportIntent::Play { playing: true } => {
                self.shared.clear_overload_latch();
                self.shared.playing.store(true, Ordering::Release);
            }
            TransportIntent::Play { playing: false } => self.stop_playing(),
            TransportIntent::Seek { step } => self.seek_to_step(step),
            TransportIntent::Reset { step } => self.hard_reset(step, sequence),
            TransportIntent::FadeSources => self.voice_pool.end_sources(),
        }
    }

    pub(super) fn poll_controls(&mut self) {
        let cutoff = self.shared.event_sequence.load(Ordering::Acquire);
        if self.shared.clear_all_meters.swap(false, Ordering::AcqRel) {
            self.mixer.clear_meters(None);
            self.clear_rack_activity_peaks();
            self.publish_mixer_meters();
        }
        self.commit_pending();

        if self.shared.audition_slot.commit_into(&mut self.audition) {
            // A sample resource has changed. No previous audition may read the
            // replacement buffer, even when this request awaits the next cutoff.
            self.voice_pool.clear_preview_voices();
            self.audition_pending = true;
        }

        // Snapshot a producer sequence boundary before reading mailboxes. Events
        // posted during this poll wait until the next poll instead of overtaking
        // older events in a previously visited slot.
        let mut count = 0;
        for index in 0..MAILBOXES {
            let packed = self.shared.events[index].load(Ordering::Acquire);
            if packed == 0 || packed == EVENT_RESERVED {
                continue;
            }
            let sequence = self.shared.event_sequences[index].load(Ordering::Relaxed);
            if sequence > cutoff {
                continue;
            }
            let track_id = self.shared.event_track_ids[index].load(Ordering::Relaxed);
            let project_generation = self.shared.event_generations[index].load(Ordering::Relaxed);
            let audition_generation =
                self.shared.event_audition_generations[index].load(Ordering::Relaxed);
            let source_lane = (packed & EVENT_HAS_BINDING != 0)
                .then(|| self.shared.event_bindings[index].load(Ordering::Relaxed));
            // Read metadata before freeing the slot for the producer.
            self.shared.events[index].store(0, Ordering::Release);
            self.poll_events[count] = LiveEvent {
                packed,
                track_id,
                sequence,
                project_generation,
                source_lane,
                audition_generation,
            };
            count += 1;
        }
        let mut has_transport = false;
        for index in 0..TRANSPORT_MAILBOXES {
            let packed = self.shared.transport_events[index].load(Ordering::Acquire);
            if packed == 0 || packed == EVENT_RESERVED {
                continue;
            }
            let sequence = self.shared.transport_sequences[index].load(Ordering::Relaxed);
            if sequence > cutoff {
                continue;
            }
            let project_generation =
                self.shared.transport_generations[index].load(Ordering::Relaxed);
            self.shared.transport_events[index].store(0, Ordering::Release);
            self.poll_events[count] = LiveEvent {
                packed,
                sequence,
                project_generation,
                ..LiveEvent::default()
            };
            count += 1;
            has_transport = true;
        }
        if has_transport {
            // Explicit transport resolves against the latest prepared score.
            self.commit_pending();
        }
        if self.audition_pending {
            if let Some(request) = self
                .audition
                .as_ref()
                .as_ref()
                .filter(|request| request.sequence <= cutoff)
            {
                self.poll_events[count] = LiveEvent {
                    packed: 6,
                    sequence: request.sequence,
                    project_generation: request.project_generation,
                    audition_generation: request.audition_generation,
                    ..LiveEvent::default()
                };
                count += 1;
                self.audition_pending = false;
            }
        }
        self.poll_events[..count].sort_unstable_by_key(|event| event.sequence);
        for idx in 0..count {
            let event = self.poll_events[idx];
            self.handle_live_event(event);
            if event.packed & 7 == 5 {
                self.shared.transport_pending.fetch_sub(1, Ordering::AcqRel);
            }
        }
        if self
            .shared
            .release_all_requested
            .swap(false, Ordering::AcqRel)
        {
            self.voice_pool.release_all_live();
        }
        self.shared
            .output
            .audition_active
            .store(self.voice_pool.has_active_audition(), Ordering::Release);
    }

    fn trigger_audition(&mut self) {
        let Some(request) = self.audition.as_ref().as_ref() else {
            self.voice_pool.stop_audition_voices();
            return;
        };
        if !matches!(request.kind, AuditionKind::Stop) {
            self.shared.clear_overload_latch();
        }
        self.audition_serial = self.audition_serial.wrapping_add(1);
        let ctx = trigger_ctx!(self);
        self.voice_pool
            .trigger_audition(&ctx, request, self.audition_serial);
    }

    fn transport_position(&self) -> f64 {
        let playing = self.shared.playing.load(Ordering::Relaxed);
        if playing && self.scheduler.is_step_due() {
            return self.play_step as f64;
        }
        let (step, frac) = self.scheduler.step_position(playing);
        step as f64 + frac
    }

    fn handle_live_event(&mut self, event: LiveEvent) {
        if event.project_generation != self.project_generation {
            self.shared
                .clear_audition_pending_for(event.audition_generation);
            return;
        }
        let tag = event.packed & 0b111;
        if tag == 6 {
            self.trigger_audition();
            self.shared
                .output
                .audition_active
                .store(self.voice_pool.has_active_audition(), Ordering::Release);
            self.shared
                .clear_audition_pending_for(event.audition_generation);
            return;
        }
        if tag == 5 {
            self.apply_transport(unpack_transport_intent(event.packed >> 3), event.sequence);
            return;
        }
        if tag == 4 {
            let rack = match (event.packed >> 3) & 0b11 {
                0 => RackRef::Master,
                2 => RackRef::Rack(event.track_id),
                _ => return,
            };
            self.mixer.clear_meters(Some(rack));
            self.publish_mixer_meters();
            return;
        }
        let Some((action, midi, velocity)) = KeyAction::unpack(event.packed) else {
            return;
        };
        let Some(track_idx) = voice_rack_index(&self.project, event.track_id) else {
            self.shared
                .clear_audition_pending_for(event.audition_generation);
            return;
        };
        if action != KeyAction::Release {
            self.shared.clear_overload_latch();
            if let Some(binding) = event.source_lane {
                self.mixer.trigger_lane(binding);
            }
            let gate_frames = (step_seconds_for_bpm(self.active_bpm) * self.sample_rate)
                .round()
                .clamp(1.0, u32::MAX as f64) as u32;
            self.mixer.trigger_rack_modulators(
                &self.project,
                self.project.automation_position(self.transport_position()),
                Some(track_idx),
                event.source_lane,
                gate_frames,
            );
        }
        let note = LiveNote {
            track_idx,
            track_id: event.track_id,
            midi,
            velocity,
        };
        match action {
            KeyAction::Cue(target) => {
                self.audition_serial = self.audition_serial.wrapping_add(1);
                let seed = self.audition_serial;
                let ctx = trigger_ctx!(self);
                self.voice_pool
                    .trigger_rack_audition(&ctx, track_idx, target, midi, velocity, seed);
                self.shared
                    .output
                    .audition_active
                    .store(self.voice_pool.has_active_audition(), Ordering::Release);
                self.shared
                    .clear_audition_pending_for(event.audition_generation);
            }
            KeyAction::Press => {
                self.audition_serial = self.audition_serial.wrapping_add(1);
                let seed = self.audition_serial;
                let ctx = trigger_ctx!(self);
                self.voice_pool.handle_live_note_on(&ctx, note, seed);
            }
            KeyAction::Release => {
                if self.shared.output.overload_tripped.load(Ordering::Acquire) {
                    return;
                }
                let ctx = trigger_ctx!(self);
                self.voice_pool
                    .handle_live_note_off(&ctx, note, &mut self.audition_serial);
            }
            KeyAction::Hit => {
                self.audition_serial = self.audition_serial.wrapping_add(1);
                let seed = self.audition_serial;
                let ctx = trigger_ctx!(self);
                self.voice_pool
                    .trigger_live_oneshot(&ctx, track_idx, midi, velocity, seed);
            }
        }
    }

    fn update_control_block(&mut self, playing: bool) {
        let (last_abs_step, frac) = self.scheduler.step_position(playing);
        self.shared
            .output
            .step_position
            .store(pack_step_position(last_abs_step, frac), Ordering::Release);
        let abs_pos = last_abs_step as f64 + frac;
        let auto_pos = self.project.automation_position(abs_pos);
        self.voice_pool
            .update_continuous_controls(&self.project, auto_pos, self.active_bpm);
        self.mixer
            .update_controls(&self.project, auto_pos, abs_pos, self.active_bpm);
    }

    fn sync_capture_gate_for_step(&self, step: u64) {
        let phase = CapturePhase::from_u8(self.shared.capture_phase.load(Ordering::Acquire));
        match phase {
            CapturePhase::Armed => {
                let quantized = self.shared.capture_quantized.load(Ordering::Relaxed);
                let punch_in = self.shared.capture_punch_in_step.load(Ordering::Acquire);
                if !quantized || step >= punch_in {
                    self.shared
                        .output
                        .capture_start_step
                        .store(step, Ordering::Release);
                    let _ = self.shared.capture_phase.compare_exchange(
                        CapturePhase::Armed as u8,
                        CapturePhase::Recording as u8,
                        Ordering::AcqRel,
                        Ordering::Relaxed,
                    );
                    self.shared.refresh_monitoring_active();
                }
            }
            CapturePhase::Recording => {
                if self.shared.capture_has_punch_out.load(Ordering::Acquire) {
                    let punch_out = self.shared.capture_punch_out_step.load(Ordering::Acquire);
                    if step >= punch_out {
                        self.finish_capture_if_recording(step);
                    }
                }
            }
            CapturePhase::Idle | CapturePhase::Finishing => {}
        }
    }

    fn finish_capture_if_recording(&self, end_step: u64) {
        let phase = CapturePhase::from_u8(self.shared.capture_phase.load(Ordering::Acquire));
        if phase != CapturePhase::Recording {
            return;
        }
        self.shared
            .output
            .capture_end_step
            .store(end_step, Ordering::Release);
        let input_running =
            AudioInputStatus::from_u8(self.shared.input.status.load(Ordering::Acquire))
                == AudioInputStatus::Running;
        let next = if input_running && self.shared.capture_tail_frames.load(Ordering::Acquire) > 0 {
            CapturePhase::Finishing
        } else {
            CapturePhase::Idle
        };
        let _ = self.shared.capture_phase.compare_exchange(
            CapturePhase::Recording as u8,
            next as u8,
            Ordering::AcqRel,
            Ordering::Relaxed,
        );
        self.shared.refresh_monitoring_active();
    }

    fn step(&mut self) {
        self.commit_pending();

        match StepScheduler::resolve_step_action(&self.project, self.play_step) {
            StepAction::StopAt(stop) => {
                self.finish_capture_if_recording(stop);
                self.play_step = stop;
                self.scheduler.seek(stop);
                self.set_active_bpm(bpm_for_step(&self.project, stop));
                self.control_counter = 0;
                self.stop_playing();
                self.shared
                    .output
                    .step_position
                    .store(pack_step_position(stop, 0.0), Ordering::Release);
                self.shared.output.next_step.store(stop, Ordering::Release);
                return;
            }
            StepAction::Trigger(step) => {
                if let Some(departure) = self.scheduler.follow_song(self.project.song_step(step)) {
                    self.leave_song_position(departure);
                }
                self.set_active_bpm(bpm_for_step(&self.project, step));
                self.sync_capture_gate_for_step(step);
                self.trigger_song_step(step);
                self.play_step = step + 1;
            }
        }

        self.shared
            .output
            .next_step
            .store(self.play_step, Ordering::Release);
        self.control_counter = 0;
    }

    fn trigger_song_step(&mut self, abs_step: u64) {
        self.shared
            .output
            .step_position
            .store(pack_step_position(abs_step, 0.0), Ordering::Release);
        let step_seconds = step_seconds_for_bpm(self.active_bpm);
        let ctx = trigger_ctx!(self);
        self.scheduler.schedule_step(
            &self.project,
            abs_step,
            step_seconds,
            self.sample_rate,
            &self.shared.output.event_overflows,
            score_trigger(ctx, &mut self.mixer, &mut self.voice_pool),
        );
    }

    fn fire_due_sub_events(&mut self) {
        let ctx = trigger_ctx!(self);
        self.scheduler
            .fire_due(score_trigger(ctx, &mut self.mixer, &mut self.voice_pool));
    }

    /// Render one event-free sub-block (`1..=out.len().min(AUDIO_SUB_BLOCK_FRAMES)`)
    /// into `out`, splitting cleanly on step boundaries, sub-step offset events, and
    /// control-rate boundaries so timing matches frame-by-frame execution exactly.
    pub(super) fn render_sub_block(&mut self, out: &mut [[f32; 2]]) -> usize {
        if out.is_empty() {
            return 0;
        }
        self.rendered_frames = self.rendered_frames.wrapping_add(1);
        let mut playing = self.shared.playing.load(Ordering::Relaxed);
        if playing {
            // Fire due sub-step events before downbeat `step()` so offset=0.9999 never inverts.
            self.fire_due_sub_events();
            if self.scheduler.is_step_due() {
                self.scheduler.consume_step_phase();
                self.step();
                playing = self.shared.playing.load(Ordering::Relaxed);
            }
        }
        // Run control block before advancing frame / step_phase to keep modulation aligned to frame 0.
        if self.control_counter == 0 {
            self.update_control_block(playing);
        }
        let frames_until_control =
            (self.control_mask as usize + 1) - (self.control_counter as usize);
        let mut limit = out
            .len()
            .min(AUDIO_SUB_BLOCK_FRAMES)
            .min(frames_until_control);
        let mut positions = [0.; AUDIO_SUB_BLOCK_FRAMES];
        let n = if playing {
            limit = limit.min(self.scheduler.frames_until_sub_event(limit));
            self.scheduler
                .advance_until_step_due(&mut positions[..limit], self.active_bpm)
        } else {
            limit
        };
        self.rendered_frames = self.rendered_frames.wrapping_add((n - 1) as u64);
        self.control_counter = self.control_counter.wrapping_add(n as u32) & self.control_mask;

        let preview = self.audition.as_ref().as_ref().map(|request| &request.kind);
        let watch_rack = self.shared.rack_watch_id.load(Ordering::Acquire);
        let watch_zone = self.shared.rack_watch_zone_id.load(Ordering::Acquire);
        let rack_tel = if watch_rack != 0 {
            if self.rack_activity.rack_id != watch_rack || self.rack_activity.zone_id != watch_zone
            {
                *self.rack_activity = RackActivityTelemetry::for_zone(watch_rack, watch_zone);
            } else {
                let decay = self.rack_activity_decay.powi(n as i32);
                self.rack_activity.decay_all(decay, TAIL_SILENCE_FLOOR_F32);
            }
            Some(self.rack_activity.as_mut())
        } else {
            if self.rack_activity.is_active() {
                *self.rack_activity = RackActivityTelemetry::default();
            }
            None
        };
        let rack_count = self.project.racks.len().min(MAX_RACKS);
        let mut audible_mask = 0u32;
        for rack_idx in 0..rack_count {
            if self.mixer.is_rack_audible(rack_idx) {
                audible_mask |= 1u32 << rack_idx;
            }
        }
        self.voice_pool.render_block(
            &self.samples,
            preview,
            n,
            audible_mask,
            &mut self.voice_block,
            rack_tel,
        );
        self.shared
            .output
            .audition_active
            .store(self.voice_pool.has_active_audition(), Ordering::Release);
        let mut mon_buf = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
        let monitor_active =
            self.monitor_drain
                .render_block(&self.shared, self.sample_rate, &mut mon_buf[..n]);
        let preview_slice: &[[f32; 2]] = if self.voice_block.preview_active {
            &self.voice_block.preview[..n]
        } else {
            &[]
        };
        let mon_slice: &[[f32; 2]] = if monitor_active { &mon_buf[..n] } else { &[] };
        // Unclipped 32-bit float Master output (clamping happens only at final DAC / WAV boundaries).
        let clock = if playing && !self.project.mixer.automations.is_empty() {
            for pos in &mut positions[..n] {
                *pos = self.project.automation_position(*pos);
            }
            StripTime::new(&self.project, &positions[..n])
        } else {
            StripTime::default()
        };
        self.mixer.process_block(
            clock,
            &self.voice_block.sources,
            self.voice_block.source_active_mask,
            preview_slice,
            mon_slice,
            &mut out[..n],
        );

        // Lock-free SPSC stereo tap ring (zero overhead when disabled).
        if self.shared.tap_enabled.load(Ordering::Relaxed) {
            let mut write = self.shared.tap_spsc.tx.write.load(Ordering::Relaxed);
            let read = self.shared.tap_spsc.rx.read.load(Ordering::Acquire);
            let free =
                (AUDIO_TAP_CAPACITY as u64).saturating_sub(write.wrapping_sub(read)) as usize;
            let to_write = n.min(free);
            for &[l, r] in &out[..to_write] {
                let slot = (write as usize) & AUDIO_TAP_MASK;
                self.shared.audio_tap[slot][0].store(l.to_bits(), Ordering::Relaxed);
                self.shared.audio_tap[slot][1].store(r.to_bits(), Ordering::Relaxed);
                write = write.wrapping_add(1);
            }
            if to_write > 0 {
                self.shared
                    .tap_spsc
                    .tx
                    .write
                    .store(write, Ordering::Release);
            }
            if to_write < n {
                self.shared
                    .tap_spsc
                    .tx
                    .dropped
                    .fetch_add((n - to_write) as u64, Ordering::Relaxed);
            }
        }

        // Peak-preserving signed-max waveform downsample at ~1_500 Hz across sample rates
        // for Master, dry Voice Racks and post-fader buses and returns.
        let (post_mask, post_scopes) = self.mixer.post_fader_scopes();
        let scope_mask = self.voice_block.scope_active_mask | post_mask;
        let mut wave_write = self.shared.output.wave_write.load(Ordering::Relaxed);
        let mut track_wave_write = self.shared.output.track_wave_write.load(Ordering::Relaxed);
        let mut wave_dirty = false;
        for (frame_idx, &frame) in out[..n].iter().enumerate() {
            let mono_sample = stereo_mid_f32(frame);
            if mono_sample.abs() >= self.wave_peak.abs() {
                self.wave_peak = mono_sample;
            }
            let mut mask = scope_mask;
            while mask != 0 {
                let rack_idx = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                if rack_idx < rack_count {
                    let s = if post_mask & (1 << rack_idx) != 0 {
                        post_scopes[rack_idx][frame_idx]
                    } else {
                        self.voice_block.track_scope[rack_idx][frame_idx]
                    };
                    if s.abs() >= self.track_wave_peak[rack_idx].abs() {
                        self.track_wave_peak[rack_idx] = s;
                    }
                }
            }
            self.wave_counter = self.wave_counter.wrapping_add(1) & self.wave_mask;
            if self.wave_counter == 0 {
                self.shared.waveform[wave_write].store(self.wave_peak.to_bits(), Ordering::Relaxed);
                wave_write = (wave_write + 1) % WAVE_SAMPLES;
                for rack_idx in 0..rack_count {
                    self.shared.track_waveform[rack_idx][track_wave_write]
                        .store(self.track_wave_peak[rack_idx].to_bits(), Ordering::Relaxed);
                    self.track_wave_peak[rack_idx] = 0.0;
                }
                track_wave_write = (track_wave_write + 1) % WAVE_SAMPLES;
                wave_dirty = true;
                self.wave_peak = 0.0;
            }
        }
        if wave_dirty {
            self.shared
                .output
                .wave_write
                .store(wave_write, Ordering::Release);
            self.shared
                .output
                .track_wave_write
                .store(track_wave_write, Ordering::Release);
        }

        // Throttle mixer meter seqlock publication to ~187.5 Hz across sample rates.
        let stride = self.meter_mask as usize + 1;
        let next_meter = self.meter_counter as usize + n;
        self.meter_counter = (next_meter & (stride - 1)) as u32;
        if next_meter >= stride {
            let [level_left, level_right] = self.mixer.master_output_peaks();
            let level = level_left.max(level_right);
            self.shared
                .output
                .peak
                .store(level.to_bits(), Ordering::Relaxed);
            self.shared
                .output
                .peak_left
                .store(level_left.to_bits(), Ordering::Relaxed);
            self.shared
                .output
                .peak_right
                .store(level_right.to_bits(), Ordering::Relaxed);
            self.publish_mixer_meters();
        }
        n
    }

    /// Render an arbitrary-length stereo output slice by splitting cleanly on
    /// control-block, sub-step event, and step boundaries (`<= AUDIO_SUB_BLOCK_FRAMES`).
    pub(super) fn render_block(&mut self, out: &mut [[f32; 2]]) {
        let mut pos = 0;
        while pos < out.len() {
            let n = self.render_sub_block(&mut out[pos..]);
            debug_assert!(n > 0);
            pos += n;
        }
    }

    #[cfg(test)]
    pub(super) fn next_frame(&mut self) -> [f32; 2] {
        let mut frame = [[0.0; 2]; 1];
        self.render_block(&mut frame);
        frame[0]
    }
}

/// Downbeats and delayed hits share the same lane trigger, envelope gate and voice dispatch.
fn score_trigger<'a>(
    ctx: ZoneTriggerCtx<'a>,
    mixer: &'a mut MixerEngine,
    voices: &'a mut VoicePool,
) -> impl FnMut(&ScoreEvent, &[ParamLock], u32, f64) + 'a {
    move |event, locks, seed, mod_pos| {
        if let Some(binding) = event.lane_id {
            mixer.trigger_lane(binding);
        }
        let gate_frames = (f64::from(event.gate.max(cadence_core::music::MIN_GATE_STEPS))
            * step_seconds_for_bpm(ctx.bpm)
            * ctx.sample_rate)
            .round()
            .clamp(1.0, u32::MAX as f64) as u32;
        mixer.trigger_rack_modulators(
            ctx.project,
            ctx.project.automation_position(mod_pos),
            Some(usize::from(event.rack_idx)),
            event.lane_id,
            gate_frames,
        );
        voices.trigger_score_event(&ctx, event, locks, seed, mod_pos);
    }
}
