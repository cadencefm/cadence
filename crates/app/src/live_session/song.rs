//! Project edits prepare the transport window before publication. Until the
//! candidate has compiled, the audible state, pending changes and take stay intact.
use super::LiveSession;
use crate::Document;
use anyhow::Result;
use cadence_core::live::{Change, Landed, Performance};
use cadence_core::material::{Boundary, Edit, EditTiming, Project};
use cadence_core::score::ScoreWindow;
use std::sync::Arc;

pub(crate) struct PreparedSong {
    performance: Performance,
    audio: ScoreWindow,
    landed: Vec<Landed>,
    immediate: Option<Vec<Edit>>,
}

impl LiveSession {
    pub(crate) fn prepare_song(
        &self,
        doc: &Document,
        next: &Project,
        edits: Vec<Edit>,
        requested: Option<Boundary>,
        label: &str,
    ) -> Result<PreparedSong> {
        let mut performance = self.perf.clone();
        let mut flags = doc.flags().clone();
        next.prune_flags(&mut flags);
        let (landed, immediate) = if doc.project().timeline_compatible(next) {
            let boundary = requested.unwrap_or(match next.timing.edits {
                EditTiming::Now => Boundary::Now,
                EditTiming::Launch => next.timing.launch,
            });
            let at = performance.boundary(next, boundary)?;
            performance.enqueue(
                at,
                Change::Song {
                    project: Arc::new(next.clone()),
                    edits: Some(edits),
                },
                label.to_owned(),
            );
            (performance.land_due(), None)
        } else {
            let landed = performance.land_all();
            performance.reset_heard(next, &flags);
            (landed, Some(edits))
        };
        let audio = performance.compile_with_grooves(
            next,
            &flags,
            Some(self.preview_patch()),
            Arc::clone(&doc.compiled().mixer.filter_grooves),
        )?;
        Ok(PreparedSong {
            performance,
            audio,
            landed,
            immediate,
        })
    }

    pub(crate) fn publish_song(&mut self, prepared: PreparedSong, label: &str) {
        self.perf = prepared.performance;
        self.audio_score = prepared.audio;
        self.record_changes(&prepared.landed);
        if let (Some(take), Some(edits)) = (self.takes.active.as_mut(), prepared.immediate) {
            take.record_song(self.perf.next_step, Some(edits), self.perf.heard(), label);
            self.takes.saved = false;
        }
    }
}
