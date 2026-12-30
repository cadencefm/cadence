//! Sample-accurate step clock and zero-allocation sub-step event scheduler.
use super::*;
use cadence_core::dsp::mix_seed;
use cadence_core::material::MAX_LINKS;
use cadence_core::mixer::MAX_RACKS;
use cadence_core::params::{InstrumentParam, RackParam};
use cadence_core::score::{ParamLock, ScoreEvent, ScoreWindow, SongStep};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) const SUB_EVENT_QUEUE: usize = 256;

const EMPTY_LOCK: ParamLock = ParamLock {
    target: InstrumentParam::Rack {
        param: RackParam::Gain,
    },
    value: 0.0,
};

#[derive(Clone)]
struct PendingSubEvent {
    fire_frame: u64,
    abs_step: u64,
    sub_ord: u32,
    seed: u32,
    rack_id: u64,
    event: ScoreEvent,
    locks: [ParamLock; MAX_LINKS],
    lock_count: usize,
}

/// Action decided at each step boundary before advancing the transport cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepAction {
    /// Stop transport and park the step cursor at the returned step.
    StopAt(u64),
    /// Trigger the score events for the returned absolute step and advance.
    Trigger(u64),
}

/// How the song leaves the place it was playing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Departure {
    /// It stops, or the musician plays from somewhere else.
    Away,
    /// A passage of this many steps is over: a loop starts over, or a jump lands.
    Onward { passage: u64 },
}

/// A short decimal tempo can be represented by an integer number of
/// ticks per frame. Only scale the grid when it round-trips exactly.
/// More precise values keep their full original floating-point tempo.
fn tempo_ticks(bpm: f64, base: f64) -> (f64, f64) {
    let mut scale = 1.;
    for _ in 0..=6 {
        let numerator = (bpm * scale).round();
        if numerator / scale == bpm {
            return (numerator, base * scale);
        }
        scale *= 10.;
    }
    (bpm, base)
}

/// Real-time step-clock and fixed-capacity sub-step delay queue.
///
/// The sub-event queue is heap-boxed once in [`StepScheduler::new`] to keep
/// debug stack frames compact and all scheduling/firing strictly zero-alloc.
pub(super) struct StepScheduler {
    frame: u64,
    // Count integer frames from a tempo anchor. Keeping the product in BPM
    // ticks avoids accumulating a rounded fractional step on every sample.
    anchor_frame: u64,
    anchor_ticks: f64,
    step_start_frame: u64,
    step_start_ticks: f64,
    bpm: f64,
    base_ticks: f64,
    frame_ticks: f64,
    step_ticks: f64,
    last_abs_step: u64,
    /// The song step that would carry straight on from the last one played.
    next_song_step: Option<u64>,
    pending_sub: Box<[Option<PendingSubEvent>]>,
    pending_count: usize,
    earliest_fire_frame: u64,
}

impl StepScheduler {
    pub(super) fn new(sample_rate: f64) -> Self {
        let step_ticks = cadence_core::dsp::STEP_BPM_SECONDS * sample_rate;
        let pending_sub = (0..SUB_EVENT_QUEUE)
            .map(|_| None)
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Self {
            frame: 0,
            anchor_frame: 0,
            anchor_ticks: 0.,
            step_start_frame: 0,
            step_start_ticks: -step_ticks,
            bpm: 1.,
            base_ticks: step_ticks,
            frame_ticks: 1.,
            step_ticks,
            last_abs_step: 0,
            next_song_step: None,
            pending_sub,
            pending_count: 0,
            earliest_fire_frame: u64::MAX,
        }
    }

    pub(super) fn clear_pending(&mut self) {
        if self.pending_count > 0 {
            for slot in self.pending_sub.iter_mut() {
                *slot = None;
            }
            self.pending_count = 0;
        }
        self.earliest_fire_frame = u64::MAX;
    }

    /// A queued fractional hit belongs to the rack that scheduled it, even if live editing
    /// reorders or removes racks between the downbeat and the delayed onset.
    pub(super) fn remap_tracks(&mut self, project: &ScoreWindow) {
        if self.pending_count == 0 {
            return;
        }
        self.earliest_fire_frame = u64::MAX;
        self.pending_count = 0;
        for slot in &mut self.pending_sub {
            let Some(hit) = slot else { continue };
            let Some(index) = voice_rack_index(project, hit.rack_id) else {
                *slot = None;
                continue;
            };
            hit.event.rack_idx = index as u8;
            self.earliest_fire_frame = self.earliest_fire_frame.min(hit.fire_frame);
            self.pending_count += 1;
        }
    }

    #[cfg(test)]
    #[inline]
    pub(super) fn pending_count(&self) -> usize {
        self.pending_count
    }

    #[cfg(test)]
    #[inline]
    pub(super) fn earliest_fire_frame(&self) -> u64 {
        self.earliest_fire_frame
    }

    /// Reset frame clock, step phase, and pending sub-events to `start_step`.
    pub(super) fn reset(&mut self, start_step: u64) {
        self.frame = 0;
        self.seek(start_step);
    }

    /// Seek step position and discard queued sub-events without resetting frame count.
    pub(super) fn seek(&mut self, step: u64) {
        self.last_abs_step = step;
        self.anchor_frame = self.frame;
        self.anchor_ticks = 0.;
        self.step_start_ticks = -self.step_ticks;
        self.step_start_frame = self.frame;
        self.clear_pending();
    }

    /// Follow the song to its next step, and say how it got there if it didn't carry straight on.
    /// Comparing steps finds every loop, jump and cue, so none has to announce itself.
    pub(super) fn follow_song(&mut self, song_step: Option<SongStep>) -> Option<Departure> {
        let next = song_step.map(|at| at.step + 1);
        let expected = std::mem::replace(&mut self.next_song_step, next)?;
        let at = song_step.filter(|at| at.step != expected)?;
        Some(
            at.ended
                .map_or(Departure::Away, |passage| Departure::Onward { passage }),
        )
    }

    #[inline]
    pub(super) fn last_abs_step(&self) -> u64 {
        self.last_abs_step
    }

    /// Return `(last_abs_step, frac)` for control-rate automation and snapshot reporting.
    #[inline]
    pub(super) fn step_position(&self, playing: bool) -> (u64, f64) {
        let frac = if playing && !self.is_step_due() {
            ((self.ticks() - self.step_start_ticks) / self.step_ticks).max(0.)
        } else {
            0.
        };
        (self.last_abs_step, frac)
    }

    #[inline]
    fn ticks(&self) -> f64 {
        self.anchor_ticks + (self.frame - self.anchor_frame) as f64 * self.frame_ticks
    }

    #[inline]
    pub(super) fn is_step_due(&self) -> bool {
        const STEP_TOLERANCE: f64 = 1e-9;
        self.ticks() + STEP_TOLERANCE * self.step_ticks >= self.step_start_ticks + self.step_ticks
    }

    pub(super) fn consume_step_phase(&mut self) {
        // Keep the tempo anchor across steps. Multiplying the total
        // frame count once avoids accumulating a rounded remainder.
        self.step_start_ticks += self.step_ticks;
        self.step_start_frame = self.frame;
    }

    #[cfg(test)]
    pub(super) fn advance_frame(&mut self) {
        self.frame += 1;
    }

    /// Maximum event-free frames (`1..=max_frames`) before the earliest pending sub-step event.
    #[inline]
    pub(super) fn frames_until_sub_event(&self, max_frames: usize) -> usize {
        if self.pending_count == 0 || self.earliest_fire_frame == u64::MAX {
            return max_frames;
        }
        self.earliest_fire_frame
            .saturating_sub(self.frame)
            .clamp(1, max_frames as u64) as usize
    }

    /// Write the musical position of each rendered frame before advancing.
    /// The caller supplies an event-free interval. Whole frames have exact
    /// increments even if a callback cuts a ramp into single samples.
    #[inline]
    pub(super) fn advance_until_step_due(&mut self, positions: &mut [f64], bpm: f64) -> usize {
        if self.bpm != bpm {
            let elapsed = (self.ticks() - self.step_start_ticks).max(0.);
            let (frame_ticks, step_ticks) = tempo_ticks(bpm, self.base_ticks);
            // Carry time past a tempo boundary in frames. A mid-step
            // edit instead keeps the current fraction of the step.
            self.anchor_ticks = if self.step_start_frame == self.frame {
                elapsed / self.frame_ticks * frame_ticks
            } else {
                elapsed / self.step_ticks * step_ticks
            };
            self.frame_ticks = frame_ticks;
            self.step_ticks = step_ticks;
            self.anchor_frame = self.frame;
            self.step_start_ticks = 0.;
            self.bpm = bpm;
        }
        let start = self.last_abs_step as f64 * self.step_ticks - self.step_start_ticks;
        let mut n = 0;
        for pos in positions {
            *pos = (start + self.ticks()) / self.step_ticks;
            self.frame += 1;
            n += 1;
            if self.is_step_due() {
                break;
            }
        }
        n
    }

    /// Determine whether `play_step` triggers normally or hits a stop boundary.
    pub(super) fn resolve_step_action(project: &ScoreWindow, play_step: u64) -> StepAction {
        if let Some(window) = project.live_window {
            if let Some(stop) = window.stop_at.filter(|&stop| play_step >= stop) {
                StepAction::StopAt(stop)
            } else {
                StepAction::Trigger(play_step)
            }
        } else {
            let total = project.arrangement_steps().max(1) as u64;
            if project.end_rule == EndRule::Stop && play_step >= total {
                StepAction::StopAt(0)
            } else {
                StepAction::Trigger(play_step)
            }
        }
    }

    /// Fire downbeat events immediately via `on_immediate` and enqueue sub-step
    /// offset events into the fixed-capacity delay queue.
    pub(super) fn schedule_step(
        &mut self,
        project: &ScoreWindow,
        abs_step: u64,
        step_seconds: f64,
        sample_rate: f64,
        event_overflows: &AtomicU64,
        mut on_immediate: impl FnMut(&ScoreEvent, &[ParamLock], u32, f64),
    ) {
        self.last_abs_step = abs_step;
        let events = project.step_events(abs_step);
        if events.is_empty() {
            return;
        }
        let step_frames = (step_seconds * sample_rate).max(1.0);
        // Clamp sub-step delay strictly inside the current step so offset=0.9999
        // always fires before the next downbeat.
        let max_delay = (step_frames.floor() as u64).saturating_sub(1).max(1);
        let mut sub_counts = [0_u32; MAX_RACKS];
        for ev in events {
            let rack_idx = usize::from(ev.rack_idx);
            let Some(sr) = project.racks.get(rack_idx) else {
                continue;
            };
            let rack_id = sr.rack.id as u32;
            let Some(count_slot) = sub_counts.get_mut(rack_idx) else {
                continue;
            };
            let sub_ord = *count_slot;
            *count_slot = sub_ord.wrapping_add(1);
            let seed = mix_seed(0, abs_step as u32)
                ^ rack_id
                ^ sub_ord.wrapping_mul(cadence_core::dsp::SECONDARY_WEYL_SALT_32);
            let locks = project.event_locks(ev);
            if locks.len() > MAX_LINKS {
                event_overflows.fetch_add(1, Ordering::Relaxed);
            }
            let locks = &locks[..locks.len().min(MAX_LINKS)];
            if ev.offset <= 1e-4 {
                on_immediate(ev, locks, seed, abs_step as f64);
            } else {
                let delay =
                    ((f64::from(ev.offset) * step_frames).round() as u64).clamp(1, max_delay);
                let fire_frame = self.frame.saturating_add(delay);
                if let Some(queue_slot) = self.pending_sub.iter_mut().find(|s| s.is_none()) {
                    // Delayed hits outlive this score borrow and any intervening publication.
                    let mut inline_locks = [EMPTY_LOCK; MAX_LINKS];
                    inline_locks[..locks.len()].copy_from_slice(locks);
                    *queue_slot = Some(PendingSubEvent {
                        fire_frame,
                        abs_step,
                        sub_ord,
                        seed,
                        rack_id: sr.id(),
                        event: ev.clone(),
                        locks: inline_locks,
                        lock_count: locks.len(),
                    });
                    self.pending_count += 1;
                    self.earliest_fire_frame = self.earliest_fire_frame.min(fire_frame);
                } else {
                    event_overflows.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    /// Drain and fire every pending sub-step event due on or before the current
    /// frame in deterministic `(fire_frame, offset, inst_idx, sub_ord)` order.
    pub(super) fn fire_due(&mut self, mut on_due: impl FnMut(&ScoreEvent, &[ParamLock], u32, f64)) {
        if self.pending_count == 0 || self.frame < self.earliest_fire_frame {
            return;
        }
        let mut due_indices = [0usize; SUB_EVENT_QUEUE];
        let mut due_count = 0usize;
        let mut next_earliest = u64::MAX;
        let mut visited = 0usize;
        for (idx, slot) in self.pending_sub.iter().enumerate() {
            if let Some(p) = slot.as_ref() {
                visited += 1;
                if p.fire_frame <= self.frame {
                    due_indices[due_count] = idx;
                    due_count += 1;
                } else {
                    next_earliest = next_earliest.min(p.fire_frame);
                }
                if visited == self.pending_count {
                    break;
                }
            }
        }
        if due_count == 0 {
            self.earliest_fire_frame = next_earliest;
            return;
        }
        if due_count > 1 {
            let pending_ref = &self.pending_sub;
            due_indices[..due_count].sort_unstable_by(|&a, &b| {
                let key = |idx: usize| {
                    pending_ref[idx]
                        .as_ref()
                        .map_or((u64::MAX, u32::MAX, u8::MAX, u32::MAX), |p| {
                            (
                                p.fire_frame,
                                p.event.offset.max(0.0).to_bits(),
                                p.event.rack_idx,
                                p.sub_ord,
                            )
                        })
                };
                key(a).cmp(&key(b))
            });
        }
        for &idx in &due_indices[..due_count] {
            if let Some(pending) = self.pending_sub[idx].take() {
                self.pending_count = self.pending_count.saturating_sub(1);
                let mod_pos = pending.abs_step as f64 + f64::from(pending.event.offset);
                let count = pending.lock_count.min(MAX_LINKS);
                on_due(
                    &pending.event,
                    &pending.locks[..count],
                    pending.seed,
                    mod_pos,
                );
            }
        }
        self.earliest_fire_frame = if self.pending_count == 0 {
            u64::MAX
        } else {
            next_earliest
        };
    }
}
