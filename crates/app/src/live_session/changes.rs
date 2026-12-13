//! Schedule a musical gesture as a single change to the audible window.
use super::LiveSession;
use crate::{document::PreparedFlags, Document};
use anyhow::{ensure, Result};
use cadence_core::live::{Change, Landed, Performance};
use cadence_core::material::{Id, Launchable, LiveFlags, NodeType};
use cadence_core::timeline::Segment;

/// All queued gestures in a batch use one transport boundary. Authored edits
/// and live rides have separate entry points and cannot be enqueued here.
pub(crate) struct LiveBatch {
    at: u64,
    flags: Option<(LiveFlags, String)>,
    changes: Vec<(Change, String)>,
}

impl LiveBatch {
    pub(crate) fn at(at: u64) -> Self {
        Self {
            at,
            flags: None,
            changes: Vec::new(),
        }
    }

    pub(crate) fn flags(&mut self, flags: LiveFlags, label: &str) {
        self.flags = Some((flags, label.into()));
    }

    pub(crate) fn launch(&mut self, lane: Id, entry: Launchable, label: String) {
        self.changes.push((Change::Launch { lane, entry }, label));
    }

    pub(crate) fn release(&mut self, lane: Id, label: String) {
        self.changes.push((Change::Release { lane }, label));
    }

    pub(crate) fn release_all(&mut self) {
        self.changes
            .push((Change::ReleaseAll, "release all".into()));
    }

    pub(crate) fn jump(&mut self, mut segment: Segment, label: String) {
        segment.from = self.at;
        self.changes.push((Change::Timeline { segment }, label));
    }
}

pub(super) struct PreparedMix {
    playback: super::PreparedPlayback,
    flags: Option<PreparedFlags>,
}

impl LiveSession {
    /// Static flags and the live score become visible together. Rack flags
    /// apply now while lane flags may wait for the next musical boundary.
    pub(crate) fn schedule(&mut self, doc: &mut Document, batch: LiveBatch) -> Result<Option<u64>> {
        let mut performance = self.perf.clone();
        let mut landed = Vec::new();
        let mut last = None;
        let flags = if let Some((flags, label)) = batch.flags {
            let prepared = doc.prepare_flags(flags)?;
            if let Some(next) = &prepared {
                let flags = next.flags();
                if !doc.flags().mixer_compatible(flags) {
                    performance.apply_rack_flags(flags);
                    landed.push(Landed {
                        at: performance.next_step,
                        change: Change::Flags {
                            flags: performance.heard_flags().clone(),
                        },
                        label: label.clone(),
                    });
                }
                if doc.flags().muted_lanes != flags.muted_lanes
                    || doc.flags().solo_lanes != flags.solo_lanes
                {
                    last = Some(performance.enqueue(
                        batch.at,
                        Change::Flags {
                            flags: flags.clone(),
                        },
                        label,
                    ));
                }
            }
            prepared
        } else {
            None
        };
        for (change, label) in batch.changes {
            if let Change::Launch { entry, lane } = &change {
                ensure!(doc.project().lane(*lane).is_some(), "Launch lane missing");
                ensure!(
                    doc.project().node_type(entry.node)? == NodeType::Notes,
                    "A launch requires playable material"
                );
            } else if let Change::Release { lane } = &change {
                ensure!(doc.project().lane(*lane).is_some(), "Release lane missing");
            }
            last = Some(performance.enqueue(batch.at, change, label));
        }
        if last.is_some() {
            landed.extend(performance.land_due());
        }
        let mix = self.prepare_mix(doc, flags, performance, landed)?;
        self.publish_mix(doc, mix);
        Ok(last)
    }

    pub(crate) fn schedule_jump(
        &mut self,
        doc: &mut Document,
        segment: Segment,
        label: String,
    ) -> Result<Option<u64>> {
        let mut batch = LiveBatch::at(segment.from);
        batch.jump(segment, label);
        self.schedule(doc, batch)
    }

    pub(crate) fn cancel_pending(
        &mut self,
        doc: &mut Document,
        all: bool,
    ) -> Result<Option<Vec<String>>> {
        let mut pending: Vec<_> = self
            .perf
            .pending()
            .iter()
            .rev()
            .filter(|p| !matches!(p.change, Change::Song { .. }))
            .take(if all { usize::MAX } else { 1 })
            .collect();
        if pending.is_empty() {
            return Ok(None);
        }
        pending.reverse();
        let had_flags = pending
            .iter()
            .any(|p| matches!(p.change, Change::Flags { .. }));
        let labels = pending.iter().map(|p| p.label.clone()).collect();
        let ids: Vec<_> = pending.iter().map(|p| p.id).collect();
        let mut performance = self.perf.clone();
        performance.remove_pending(&ids);
        let flags = if had_flags {
            Self::scheduled_flags(&performance)
        } else {
            doc.flags()
        };
        let flags = doc.prepare_flags(flags.clone())?;
        let mix = self.prepare_mix(doc, flags, performance, Vec::new())?;
        self.publish_mix(doc, mix);
        Ok(Some(labels))
    }

    fn scheduled_flags(performance: &Performance) -> &LiveFlags {
        // Flag changes retain insertion order and never overtake one another.
        performance
            .pending()
            .iter()
            .rev()
            .find_map(|p| match &p.change {
                Change::Flags { flags } => Some(flags),
                _ => None,
            })
            .unwrap_or_else(|| performance.heard_flags())
    }

    pub(super) fn prepare_mix(
        &self,
        doc: &Document,
        flags: Option<PreparedFlags>,
        performance: Performance,
        landed: Vec<Landed>,
    ) -> Result<PreparedMix> {
        let effective = flags.as_ref().map_or(doc.flags(), PreparedFlags::flags);
        let playback = self.prepare_playback(
            doc.filter_grooves_bank(),
            doc.project(),
            effective,
            performance,
            landed,
        )?;
        Ok(PreparedMix { flags, playback })
    }

    pub(super) fn publish_mix(&mut self, doc: &mut Document, mix: PreparedMix) {
        if let Some(flags) = mix.flags {
            doc.install_flags(flags);
        }
        self.publish(mix.playback);
    }
}
