//! Authoritative performance transitions shared by transport, launches and capture.
use super::{LiveSession, Transport};
use crate::Document;
use cadence_core::follow::FollowState;
use cadence_core::live::{Change, Landed, Performance};
use cadence_core::material::Audition;
use cadence_core::mixer::LiveFlags;
use cadence_core::music::EndRule;
use cadence_core::params::ParamRef;
use cadence_core::playback::{LiveProjection, PlaybackRequest};
use cadence_core::timeline::Segment;

impl LiveSession {
    pub(crate) fn performance(&self) -> &Performance {
        &self.perf
    }
    pub(crate) fn transport(&self) -> &Transport {
        &self.transport
    }
    pub(crate) fn follow(&self) -> &FollowState {
        &self.follow
    }
    pub(crate) fn enable_follow(&mut self, enabled: bool) {
        self.follow.set_enabled(enabled);
    }
    pub(crate) fn toggle_follow(&mut self) {
        self.follow.toggle();
    }
    pub(crate) fn suspend_follow(&mut self) {
        self.follow.suspend();
    }

    pub(crate) fn projection(&self, step: u64) -> LiveProjection<'_> {
        Self::project_live(&self.perf, step)
    }

    fn project_live(perf: &Performance, step: u64) -> LiveProjection<'_> {
        LiveProjection {
            transport_step: step,
            segment: Some(perf.timeline().segment_at(step)),
            active: perf.active(),
            audition: perf.audition,
        }
    }

    pub(crate) fn observe_follow(&mut self, doc: &Document, step: u64, request: PlaybackRequest) {
        let live = Self::project_live(&self.perf, step);
        let _ = self
            .follow
            .observe_live(doc.project(), doc.flags(), live, request);
    }

    pub(crate) fn set_clock(&mut self, step: u64, next_step: u64, playing: bool) {
        self.transport.step = step;
        self.perf.next_step = next_step;
        self.perf.playing = playing;
    }

    pub(crate) fn set_playing(&mut self, playing: bool) {
        self.perf.playing = playing;
    }
    pub(crate) fn seek(&mut self, now: u64) {
        self.set_clock(now, now, self.perf.playing);
    }
    pub(crate) fn remember_loop(&mut self, region: Option<(u32, u32)>) {
        self.transport.loop_region = region;
    }

    pub(crate) fn set_segment(&mut self, segment: Segment, label: &str) {
        self.perf.set_segment(segment);
        if let Some(take) = self.takes.active.as_mut() {
            take.record_segment(segment.from, segment, label);
            self.takes.saved = false;
        }
    }

    pub(crate) fn replace_timeline(&mut self, segment: Segment, label: &str) {
        self.perf.cancel_pending_timeline();
        self.set_segment(segment, label);
    }

    pub(crate) fn rewind_song(&mut self, end: EndRule) {
        self.follow.clear_anchors();
        self.takes.growing_keeps.clear();
        self.clear_staging();
        self.perf.clear_active();
        self.perf.pending.clear();
        self.perf.audition = None;
        self.perf.set_segment(Segment::new(0, 0, None, end));
        self.set_clock(0, 0, false);
        self.transport.parked = None;
    }

    pub(crate) fn stop_score_audition(&mut self) -> Option<Audition> {
        let audition = self.perf.audition.take()?;
        if audition.solo {
            let (step, next, segment) =
                self.transport
                    .parked
                    .take()
                    .unwrap_or((0, 0, self.perf.heard_segment()));
            self.set_clock(step, next, false);
            self.perf.set_segment(segment);
        }
        Some(audition)
    }

    pub(crate) fn enqueue(&mut self, at: u64, change: Change, label: String) -> u64 {
        self.perf.enqueue(at, change, label)
    }

    pub(crate) fn land_due(&mut self) -> Vec<Landed> {
        let landed = self.perf.land_due();
        self.record_changes(&landed);
        landed
    }

    pub(crate) fn cancel_pending(&mut self, all: bool) -> Option<(Vec<String>, bool)> {
        let mut pending = self
            .perf
            .pending
            .iter()
            .rev()
            .filter(|p| !matches!(p.change, Change::Song { .. }))
            .take(if all { usize::MAX } else { 1 })
            .collect::<Vec<_>>();
        if pending.is_empty() {
            return None;
        }
        pending.reverse();
        let flags = pending
            .iter()
            .any(|p| matches!(p.change, Change::Flags { .. }));
        let labels = pending.iter().map(|p| p.label.clone()).collect();
        let ids = pending.iter().map(|p| p.id).collect::<Vec<_>>();
        self.perf.remove_pending(&ids);
        Some((labels, flags))
    }

    pub(crate) fn reset_heard(&mut self, doc: &Document) {
        self.perf.reset_heard(doc.project(), doc.flags());
    }

    pub(crate) fn apply_rack_flags(&mut self, flags: &LiveFlags, label: &str) {
        self.perf.apply_rack_flags(flags);
        if let Some(take) = self.takes.active.as_mut() {
            take.record_flags(self.perf.next_step, self.perf.heard_flags().clone(), label);
            self.takes.saved = false;
        }
    }

    pub(crate) fn ride(&mut self, target: ParamRef, value: Option<f32>, label: String) {
        let landed = self.perf.set_live_value(target, value, label);
        self.record_changes(&[landed]);
    }
}
