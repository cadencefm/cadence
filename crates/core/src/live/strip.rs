//! Immediate Out-strip writes coexist with quantized song changes.
use super::{Change, Landed, Pending, Performance};
use crate::material::{Boundary, Edit, EditTiming, LiveFlags, Project};
use anyhow::Result;
use std::sync::Arc;

/// The same strip writes applied to each distinct musical revision, including
/// the one a take will start from if recording is armed before the next bar.
struct StripUpdate {
    heard: Arc<Project>,
    pending: Arc<Vec<Pending>>,
}

impl StripUpdate {
    fn prepare(
        performance: &Performance,
        before: &Project,
        next: &Project,
        edits: &[Edit],
    ) -> Option<Self> {
        if performance.pending.is_empty() || !Edit::strip_only(edits) {
            return None;
        }
        let mut pending = Arc::clone(&performance.pending);
        let last = pending
            .iter()
            .rposition(|p| matches!(p.change, Change::Song { .. }));
        let latest = last
            .and_then(|index| match &pending[index].change {
                Change::Song { project, .. } => Some(project.as_ref()),
                _ => None,
            })
            .unwrap_or(performance.heard());
        // A history delta must describe the entire change.
        if latest != before || !reproduces(before, edits, next) {
            return None;
        }
        let heard = if let Some(last) = last {
            let heard = performance.heard().edited(edits).ok()?;
            let mut previous = &heard;
            for (index, event) in Arc::make_mut(&mut pending).iter_mut().enumerate() {
                let Change::Song {
                    project,
                    edits: batch,
                } = &mut event.change
                else {
                    continue;
                };
                let patched = if index == last {
                    next.clone()
                } else {
                    project.edited(edits).ok()?
                };
                retain_replay_edits(previous, batch, &patched);
                *project = Arc::new(patched);
                previous = project;
            }
            heard
        } else {
            next.clone()
        };
        Some(Self {
            heard: Arc::new(heard),
            pending,
        })
    }
}

/// A queued delta can still contain a superseded fader setting or a
/// previous sample filename. Replay the snapshot if that delta diverges.
pub(super) fn retain_replay_edits(
    previous: &Project,
    edits: &mut Option<Arc<[Edit]>>,
    expected: &Project,
) {
    if edits
        .as_ref()
        .is_some_and(|delta| !reproduces(previous, delta, expected))
    {
        *edits = None;
    }
}

fn reproduces(before: &Project, edits: &[Edit], expected: &Project) -> bool {
    before.edited(edits).is_ok_and(|replay| replay == *expected)
}

impl Performance {
    /// Schedule one authored revision and return exactly the changes heard now.
    /// Gain and pan take effect on every revision without moving its boundary.
    pub fn apply_song(
        &mut self,
        before: &Project,
        next: &Project,
        flags: &LiveFlags,
        edits: Vec<Edit>,
        requested: Option<Boundary>,
        label: &str,
    ) -> Result<Vec<Landed>> {
        if before.timeline_compatible(next) {
            let boundary = requested.unwrap_or(match next.timing.edits {
                EditTiming::Now => Boundary::Now,
                EditTiming::Launch => next.timing.launch,
            });
            let at = self.boundary(next, boundary)?;
            self.enqueue(
                at,
                Change::Song {
                    project: Arc::new(next.clone()),
                    edits: Some(edits.into()),
                },
                label.to_owned(),
            );
            return Ok(self.land_due());
        }
        let mut landed = if let Some(update) = StripUpdate::prepare(self, before, next, &edits) {
            self.state.project = update.heard;
            self.pending = update.pending;
            self.sequence += 1;
            Vec::new()
        } else {
            let landed = self.land_all();
            self.reset_heard(next, flags);
            landed
        };
        if !edits.is_empty() {
            landed.push(Landed {
                at: self.next_step,
                change: Change::Song {
                    project: self.heard_snapshot(),
                    edits: Some(edits.into()),
                },
                label: label.to_owned(),
            });
        }
        Ok(landed)
    }
}
