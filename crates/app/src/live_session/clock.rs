//! Authoritative performance transitions shared by transport, launches and capture.
use super::{LiveSession, Transport};
use crate::Document;
use crate::HostIo;
use anyhow::Result;
use cadence_core::follow::FollowState;
use cadence_core::live::{Landed, Performance};
use cadence_core::material::Audition;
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
        LiveProjection::at(&self.perf, step)
    }

    pub(crate) fn observe_follow(&mut self, doc: &Document, step: u64, request: PlaybackRequest) {
        let live = LiveProjection::at(&self.perf, step);
        let _ = self
            .follow
            .observe_live(doc.project(), doc.flags(), live, request);
    }

    pub(crate) fn set_clock(&mut self, step: u64, next_step: u64, playing: bool) {
        if step < self.transport.step {
            self.pass += 1;
        }
        self.transport.step = step;
        self.perf.next_step = next_step;
        self.set_playing(playing);
    }

    pub(crate) fn set_playing(&mut self, playing: bool) {
        if playing && !self.perf.playing {
            self.pass += 1;
        }
        self.perf.playing = playing;
    }

    /// Which uninterrupted run of playback this is. The clock can show the same step again in a
    /// later one.
    pub(crate) fn pass(&self) -> u64 {
        self.pass
    }
    pub(crate) fn seek(&mut self, now: u64) {
        self.set_clock(now, now, self.perf.playing);
    }
    pub(crate) fn remember_loop(&mut self, region: Option<(u32, u32)>) {
        self.transport.loop_region = region;
    }

    /// Stop discards future performance gestures, but any already authored
    /// song edits must play on the next pass even if their boundary was ahead.
    pub(crate) fn rewind_song(
        &mut self,
        doc: &mut Document,
        io: &dyn HostIo,
    ) -> Result<Option<anyhow::Error>> {
        let mut performance = self.perf.clone();
        performance.land_due();
        let mut flags = performance.heard_flags().clone();
        doc.project().prune_flags(&mut flags);
        performance.clear_active();
        performance.reset_heard(doc.project(), &flags);
        performance.audition = None;
        performance.set_segment(Segment::new(0, 0, None, doc.project().end));
        performance.next_step = 0;
        performance.playing = false;
        let mix = self.prepare_mix(doc, doc.prepare_flags(flags)?, performance, Vec::new())?;

        // The journal closes at the old clock. Its recoverable I/O failure
        // must still allow the host to receive the stop and seek commands.
        let warning = self.finish_take(io).err();
        self.publish_mix(doc, mix);
        self.follow.clear_anchors();
        self.end_growth();
        self.clear_staging();
        self.transport.step = 0;
        self.transport.parked = None;
        Ok(warning)
    }

    pub(crate) fn start_score_audition(
        &mut self,
        doc: &Document,
        audition: Audition,
    ) -> Result<()> {
        let mut performance = self.perf.clone();
        if audition.solo {
            performance.next_step = 0;
            performance.playing = true;
        }
        performance.audition = Some(audition);
        let prepared =
            self.prepare_playback(doc, doc.project(), doc.flags(), performance, Vec::new())?;
        if audition.solo {
            self.transport.parked.get_or_insert((
                self.transport.step,
                self.perf.next_step,
                self.perf.heard_segment(),
            ));
            self.transport.step = 0;
        }
        self.audition.clear_preview();
        self.publish(prepared);
        Ok(())
    }

    pub(crate) fn stop_score_audition(&mut self, doc: &Document) -> Result<Option<Audition>> {
        let Some(audition) = self.perf.audition else {
            return Ok(None);
        };
        let mut performance = self.perf.clone();
        let mut transport = self.transport;
        performance.audition = None;
        if audition.solo {
            let (step, next, segment) =
                transport
                    .parked
                    .take()
                    .unwrap_or((0, 0, performance.heard_segment()));
            transport.step = step;
            performance.next_step = next;
            performance.playing = false;
            performance.set_segment(segment);
        }
        let prepared =
            self.prepare_playback(doc, doc.project(), doc.flags(), performance, Vec::new())?;
        self.transport = transport;
        self.publish(prepared);
        Ok(Some(audition))
    }

    pub(crate) fn land_due(&mut self) -> Vec<Landed> {
        let landed = self.perf.land_due();
        self.record_changes(&landed);
        landed
    }
}
