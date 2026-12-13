//! A prepared performance carries the exact window that will be published.
//! No candidate changes reach the take until compilation has succeeded.
use super::LiveSession;
use crate::document::CompiledSong;
use crate::{Document, HostIo};
use anyhow::{ensure, Result};
use cadence_core::live::{Change, Landed, Performance};
use cadence_core::material::{Boundary, Edit, EditTiming, LiveFlags, Project};
use cadence_core::params::ParamRef;
use cadence_core::score::ScoreWindow;
use cadence_core::timeline::Segment;
use std::sync::Arc;

/// One normalized performance change, optionally accompanying an authored edit.
pub(crate) struct Ride {
    target: ParamRef,
    value: Option<f32>,
    label: String,
}

impl Ride {
    pub(crate) fn set(target: ParamRef, value: f32, label: String) -> Result<Self> {
        ensure!(
            (0.0..=1.0).contains(&value),
            "A live value is within 0.0..=1.0 (or 0%..=100%)"
        );
        Ok(Self {
            target,
            value: Some(value),
            label,
        })
    }

    pub(crate) fn release(target: ParamRef, label: String) -> Self {
        Self {
            target,
            value: None,
            label,
        }
    }
}

pub(crate) struct PreparedPlayback {
    performance: Performance,
    audio: ScoreWindow,
    landed: Vec<Landed>,
}

/// The ring on the audio thread stays in use until the host accepts an outcome.
/// Retain it intact while the controller tries an operation on the authored song.
pub(crate) struct SuspendedPlayback {
    audio: ScoreWindow,
    base: u64,
    voice: Option<crate::preview::PreviewAuditionState>,
}

impl SuspendedPlayback {
    pub(crate) fn restore(self, session: &mut LiveSession) {
        session.audio_score = self.audio;
        session.perf.base = self.base;
        if let Some(voice) = self.voice {
            session.audition.preview = Some(voice);
        }
    }

    pub(crate) fn had_voice(&self) -> bool {
        self.voice.is_some()
    }
}

impl LiveSession {
    pub(crate) fn switch_preview_window(
        &mut self,
        doc: &Document,
        song: &Project,
        rack: Option<cadence_core::material::Id>,
    ) -> Result<Box<SuspendedPlayback>> {
        let base = self.perf.base;
        let audio = self.compile_window(doc, song)?;
        let voice = self.audition.preview.take_if(|voice| matches!(
            voice.target,
            crate::preview::PreviewAuditionTarget::RackVoiceNote { rack_id, .. } if Some(rack_id) == rack
        ));
        Ok(Box::new(SuspendedPlayback {
            audio: std::mem::replace(&mut self.audio_score, audio),
            base,
            voice,
        }))
    }

    pub(super) fn prepare_playback(
        &self,
        grooves: Arc<[cadence_core::filter_patterns::CompiledFilterPattern]>,
        project: &Project,
        flags: &LiveFlags,
        mut performance: Performance,
        landed: Vec<Landed>,
    ) -> Result<PreparedPlayback> {
        let audio = performance.compile_with_grooves(
            project,
            flags,
            Some(self.preview_patch()),
            grooves,
        )?;
        Ok(PreparedPlayback {
            performance,
            audio,
            landed,
        })
    }

    pub(crate) fn publish(&mut self, prepared: PreparedPlayback) {
        self.perf = prepared.performance;
        self.audio_score = prepared.audio;
        self.record_changes(&prepared.landed);
    }

    pub(crate) fn replace_timeline(
        &mut self,
        doc: &Document,
        segment: Segment,
        label: &str,
    ) -> Result<()> {
        self.remap(doc, segment, label, None)
    }

    /// A playback cue cannot move the clock if an armed journal fails to open.
    pub(crate) fn cue_for_playback(
        &mut self,
        doc: &Document,
        segment: Segment,
        label: &str,
        io: &dyn HostIo,
    ) -> Result<()> {
        self.remap(doc, segment, label, Some(io))
    }

    fn remap(
        &mut self,
        doc: &Document,
        segment: Segment,
        label: &str,
        start: Option<&dyn HostIo>,
    ) -> Result<()> {
        let mut performance = self.perf.clone();
        performance.cancel_pending_timeline();
        performance.set_segment(segment);
        let opening = start.filter(|_| self.takes.is_armed() && !self.takes.is_recording());
        let landed = if opening.is_some() {
            // The newly opened journal already starts on this segment.
            performance.land_due();
            Vec::new()
        } else {
            vec![Landed {
                at: segment.from,
                change: Change::Timeline { segment },
                label: label.into(),
            }]
        };
        let prepared = self.prepare_playback(
            doc.filter_grooves_bank(),
            doc.project(),
            doc.flags(),
            performance,
            landed,
        )?;
        if let Some(io) = opening {
            self.takes
                .open_journal(io, &prepared.performance, &self.filter_grooves)?;
        }
        self.publish(prepared);
        Ok(())
    }

    pub(crate) fn prepare_new_document(
        &self,
        song: CompiledSong<'_>,
        flags: &LiveFlags,
    ) -> Result<PreparedPlayback> {
        let performance = Performance::new_with_flags(song.project(), flags.clone());
        self.prepare_playback(
            song.grooves(),
            song.project(),
            flags,
            performance,
            Vec::new(),
        )
    }

    pub(crate) fn prepare_recovery(
        &self,
        doc: &Document,
        project: &Project,
        flags: &LiveFlags,
    ) -> Result<PreparedPlayback> {
        let mut performance = self.perf.clone();
        performance.reset_heard(project, flags);
        let mut landed = Vec::new();
        if self.takes.is_recording() {
            let at = performance.next_step;
            landed.push(Landed {
                at,
                change: Change::Song {
                    project: performance.heard_snapshot(),
                    edits: None,
                },
                label: "Recover project".into(),
            });
            if self.perf.heard_flags() != flags {
                landed.push(Landed {
                    at,
                    change: Change::Flags {
                        flags: flags.clone(),
                    },
                    label: "Recover mute and solo".into(),
                });
            }
        }
        self.prepare_playback(
            doc.filter_grooves_bank(),
            project,
            flags,
            performance,
            landed,
        )
    }

    /// A continuing Keep changes the arrangement under a sounding override.
    /// Preserve the original landing times of queued launches and lane flags.
    pub(crate) fn prepare_growth(
        &self,
        doc: &Document,
        project: &Project,
        edits: Vec<Edit>,
    ) -> Result<PreparedPlayback> {
        let mut performance = self.perf.clone();
        performance.update_heard_project(project, self.perf.heard_flags());
        let landed = vec![Landed {
            at: performance.next_step,
            change: Change::Song {
                project: performance.heard_snapshot(),
                edits: Some(edits.into()),
            },
            label: "Extend kept passage".into(),
        }];
        self.prepare_playback(
            doc.filter_grooves_bank(),
            project,
            doc.flags(),
            performance,
            landed,
        )
    }

    pub(crate) fn prepare_song(
        &self,
        doc: &Document,
        song: CompiledSong<'_>,
        edits: Vec<Edit>,
        requested: Option<Boundary>,
        label: &str,
        rides: Vec<Ride>,
    ) -> Result<PreparedPlayback> {
        let mut performance = self.perf.clone();
        let next = song.project();
        let mut flags = doc.flags().clone();
        next.prune_flags(&mut flags);
        let mut landed = if doc.project().timeline_compatible(next) {
            let boundary = requested.unwrap_or(match next.timing.edits {
                EditTiming::Now => Boundary::Now,
                EditTiming::Launch => next.timing.launch,
            });
            let at = performance.boundary(next, boundary)?;
            performance.enqueue(
                at,
                Change::Song {
                    project: Arc::new(next.clone()),
                    edits: Some(edits.into()),
                },
                label.to_owned(),
            );
            performance.land_due()
        } else {
            let mut landed = performance.land_all();
            performance.reset_heard(next, &flags);
            if !edits.is_empty() {
                landed.push(Landed {
                    at: performance.next_step,
                    change: Change::Song {
                        project: performance.heard_snapshot(),
                        edits: Some(edits.into()),
                    },
                    label: label.to_owned(),
                });
            }
            landed
        };
        apply_rides(&mut performance, next, rides, &mut landed)?;
        self.prepare_playback(song.grooves(), next, &flags, performance, landed)
    }

    pub(crate) fn apply_rides(&mut self, doc: &Document, rides: Vec<Ride>) -> Result<bool> {
        let mut performance = self.perf.clone();
        let mut landed = Vec::with_capacity(rides.len());
        apply_rides(&mut performance, doc.project(), rides, &mut landed)?;
        if landed.is_empty() {
            return Ok(false);
        }
        let update = self.prepare_playback(
            doc.filter_grooves_bank(),
            doc.project(),
            doc.flags(),
            performance,
            landed,
        )?;
        self.publish(update);
        Ok(true)
    }
}

fn apply_rides(
    performance: &mut Performance,
    project: &Project,
    rides: Vec<Ride>,
    landed: &mut Vec<Landed>,
) -> Result<()> {
    for Ride {
        target,
        value,
        label,
    } in rides
    {
        project.validate_address(target)?;
        if value.is_none() && performance.live_value(target).is_none() {
            continue;
        }
        landed.push(performance.set_live_value(target, value, label));
    }
    Ok(())
}
