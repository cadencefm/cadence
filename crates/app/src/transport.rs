//! One transport owner (`Transport`) plus song loop & end-rule controls.
//!
//! `\` switches between playing the arrangement and looping a region of it;
//! `[` and `]` in Arrange set the region at the cursor; `Action::SetLoopRegion` takes the exact
//! same path. The song's end rule decides what song playback does at the end.
use super::*;
use cadence_core::live::Change;
use cadence_core::music::EndRule;
use cadence_core::timeline::Segment;

/// Transport viewport & loop state (`step`, `loop_region`, `parked`).
///
/// Authoritative playback status (`playing`) and trigger clock (`next_step`) live exclusively
/// on [`App::live`] (`cadence_core::live::Performance`) so transport and live performance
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

impl App {
    pub fn playing(&self) -> bool {
        self.session.perf.playing
    }

    pub fn transport_step(&self) -> u64 {
        self.session.transport.step
    }

    pub fn transport_next(&self) -> u64 {
        self.session.perf.next_step
    }

    /// Atomically update the single shared transport + live clock state.
    pub(crate) fn set_clock(&mut self, step: u64, next_step: u64, playing: bool) {
        self.session.transport.step = step;
        self.session.perf.next_step = next_step;
        self.session.perf.playing = playing;
    }

    /// The remembered loop brackets, as a half-open range of song steps.
    pub fn loop_region(&self) -> Option<(u32, u32)> {
        self.session.transport.loop_region
    }

    pub fn end_rule(&self) -> EndRule {
        self.doc.project().end
    }

    /// The region the timeline is looping right now, if any.
    pub fn playing_loop(&self) -> Option<(u32, u32)> {
        let (start, len) = self.session.perf.heard_segment().region?;
        Some((start as u32, (start + len) as u32))
    }

    /// Exit any active loop and play the song linearly from the current position.
    pub(super) fn disable_loop(&mut self) -> Result<Outcome> {
        self.session.perf.cancel_pending_timeline();
        let now = self.session.perf.next_step;
        let song = self.song_position(now);
        let segment = Segment::new(now, song, None, self.end_rule());
        self.session.perf.set_segment(segment);
        if let Some(take) = &mut self.session.takes.active {
            take.record_segment(now, segment, "song");
        }
        self.refresh_audio()?;
        self.status = "Playing the song".into();
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    /// Clear remembered `[` / `]` loop brackets and return to linear song playback.
    pub(super) fn clear_loop_region(&mut self) -> Result<Outcome> {
        self.session.transport.loop_region = None;
        let out = if self.playing_loop().is_some() {
            self.disable_loop()?
        } else {
            Outcome::default()
        };
        self.status = "Cleared loop points".into();
        Ok(out)
    }

    /// Loop `region` `(start_step, end_step)` on the timeline.
    ///
    /// - Paused: remaps immediately at `now` (keeping position if inside `region`,
    ///   otherwise snapping to `region.0`).
    /// - Playing inside `region`: remaps immediately at `now` with zero discontinuity.
    /// - Playing outside `region`: schedules `Change::Timeline` on the launch boundary
    ///   entering at `region.0`.
    pub(super) fn activate_loop(&mut self, region: (u32, u32)) -> Result<Outcome> {
        let total = self.doc.project().arrangement_steps() as u32;
        ensure!(
            region.0 < total,
            "The loop region starts past the song's end"
        );
        let region = (region.0, region.1.min(total).max(region.0 + 1));
        self.session.transport.loop_region = Some(region);
        let start = u64::from(region.0);
        let end = u64::from(region.1);
        let len = end - start;
        let now = self.session.perf.next_step;
        let cur_song = self.song_position_opt(now);
        let bar_map = self.doc.project().bar_map();
        let start_bar = bar_map.bar_at_step(start).bar + 1;
        let end_bar = bar_map.bars_covering(end).max(start_bar);
        let label = format!("Looping bars {start_bar}–{end_bar}");

        if !self.session.perf.playing {
            self.session.perf.cancel_pending_timeline();
            let song = cur_song
                .filter(|&s| (start..end).contains(&s))
                .unwrap_or(start);
            let segment = Segment::new(now, song, Some((start, len)), self.end_rule());
            self.session.perf.set_segment(segment);
            if let Some(take) = &mut self.session.takes.active {
                take.record_segment(now, segment, "loop");
            }
            self.refresh_audio()?;
            self.status = label;
            return Ok(Outcome {
                changed: true,
                ..Outcome::default()
            });
        }

        if let Some(song) = cur_song.filter(|&s| (start..end).contains(&s)) {
            self.session.perf.cancel_pending_timeline();
            let segment = Segment::new(now, song, Some((start, len)), self.end_rule());
            self.session.perf.set_segment(segment);
            if let Some(take) = &mut self.session.takes.active {
                take.record_segment(now, segment, "loop");
            }
            self.refresh_audio()?;
            self.status = label;
            return Ok(Outcome {
                changed: true,
                ..Outcome::default()
            });
        }

        let at = self
            .session
            .perf
            .boundary(self.doc.project(), self.doc.project().timing.launch)?;
        let segment = Segment::new(at, start, Some((start, len)), self.end_rule());
        let pending_id = self
            .session
            .perf
            .enqueue(at, Change::Timeline { segment }, label.clone());
        let landed = self.session.perf.land_due();
        self.record_landed(landed);
        self.refresh_audio()?;
        self.status = self.describe_landing(&label, pending_id);
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    /// `\`: loop the remembered region, or else the section under the Arrange
    /// cursor, or else the full song; from a loop, return to linear song playback.
    pub(super) fn toggle_song_loop(&mut self) -> Result<Outcome> {
        if self.playing_loop().is_some()
            || self
                .session
                .perf
                .pending_timeline()
                .is_some_and(|(_, seg)| seg.region.is_some())
        {
            return self.disable_loop();
        }
        let cursor = self.workspace.arrange().step;
        let total = self.doc.project().arrangement_steps().max(1) as u32;
        let region = self.session.transport.loop_region.unwrap_or_else(|| {
            self.placed_section_at(cursor)
                .map_or((0, total), |placed| placed.region())
        });
        self.activate_loop(region)
    }

    pub(super) fn set_end_rule(&mut self, end: EndRule) -> Result<Outcome> {
        self.commit_edit(Edit::SetEndRule { end })?;
        self.status = format!(
            "At the end the song will {}",
            match end {
                EndRule::Loop => "loop to the start",
                EndRule::Stop => "stop",
                EndRule::Continue => "keep playing",
            }
        );
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }
}
