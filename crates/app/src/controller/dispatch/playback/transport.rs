//! One transport owner (`Transport`) plus song loop & end-rule controls.
//!
//! `\` switches between playing the arrangement and looping a region of it;
//! `[` and `]` in Arrange set the region at the cursor; `Action::SetLoopRegion` takes the exact
//! same path. The song's end rule decides what song playback does at the end.
use super::*;
use cadence_core::music::EndRule;
use cadence_core::timeline::Segment;

/// Transport viewport & loop state (`step`, `loop_region`, `parked`).
///
/// Authoritative playback status (`playing`) and trigger clock (`next_step`) live exclusively
/// on [`cadence_core::live::Performance`] so transport and live performance
/// never duplicate or drift out of sync.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transport {
    /// Last observed transport step on the unbounded ring clock.
    pub step: u64,
    /// Remembered loop brackets `(start_step, end_step)` in song steps.
    pub loop_region: Option<(u32, u32)>,
    /// Saved song state while solo-auditioning from stopped transport:
    /// `(step, next_step, segment)`.
    pub parked: Option<(u64, u64, Segment)>,
}

impl crate::Playback {
    pub fn playing(&self) -> bool {
        self.performance().playing
    }

    pub fn transport_step(&self) -> u64 {
        self.transport().step
    }

    pub fn transport_next(&self) -> u64 {
        self.performance().next_step
    }

    /// The remembered loop brackets, as a half-open range of song steps.
    pub fn loop_region(&self) -> Option<(u32, u32)> {
        self.transport().loop_region
    }

    pub fn end_rule(&self) -> EndRule {
        self.document().project().end
    }

    /// The region the timeline is looping right now, if any.
    pub fn playing_loop(&self) -> Option<(u32, u32)> {
        let (start, len) = self.performance().heard_segment().region?;
        Some((start as u32, (start + len) as u32))
    }

    pub(super) fn loop_plan(&self, change: LoopChange, cursor: u32) -> Result<LoopPlan> {
        let project = self.document().project();
        let total = project.arrangement_steps().max(1) as u32;
        let (start, end) = match change {
            LoopChange::Disable => return Ok(LoopPlan::Song { clear: false }),
            LoopChange::Clear => return Ok(LoopPlan::Song { clear: true }),
            LoopChange::Toggle
                if self.playing_loop().is_some()
                    || self
                        .performance()
                        .pending_timeline()
                        .is_some_and(|(_, seg)| seg.region.is_some()) =>
            {
                return Ok(LoopPlan::Song { clear: false });
            }
            LoopChange::Toggle => self.loop_region().unwrap_or_else(|| {
                self.document()
                    .placed_section_at(cursor)
                    .map_or((0, total), |placed| placed.region())
            }),
            LoopChange::Section(id) => {
                let section = project.section(id).context("Section missing")?;
                self.next_instance_of(id, cursor)
                    .with_context(|| {
                        format!("Section '{}' is not placed on the song", section.name)
                    })?
                    .region()
            }
            LoopChange::Span { start, length } => {
                ensure!(length > 0, "A loop is at least 1 bar long");
                (start, start.saturating_add(length))
            }
        };
        ensure!(start < total, "The loop region starts past the song's end");
        let region = (start, end.min(total).max(start + 1));
        let (start, end) = (u64::from(region.0), u64::from(region.1));
        let now = self.transport_next();
        let bar_map = project.bar_map();
        let start_bar = bar_map.bar_at_step(start).bar + 1;
        let end_bar = bar_map.bars_covering(end).max(start_bar);
        let label = format!("Looping bars {start_bar}–{end_bar}");
        let inside = self
            .song_position_opt(now)
            .filter(|song| (start..end).contains(song));
        let scheduled = self.playing() && inside.is_none();
        let at = if scheduled {
            self.performance()
                .boundary(project, project.timing.launch)?
        } else {
            now
        };
        let segment = Segment::new(
            at,
            inside.unwrap_or(start),
            Some((start, end - start)),
            self.end_rule(),
        );
        Ok(LoopPlan::Region {
            segment,
            region,
            label,
            scheduled,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopChange {
    Clear,
    Disable,
    Toggle,
    Span { start: u32, length: u32 },
    Section(Id),
}

pub(super) enum LoopPlan {
    Song {
        clear: bool,
    },
    Region {
        segment: Segment,
        region: (u32, u32),
        label: String,
        scheduled: bool,
    },
}
