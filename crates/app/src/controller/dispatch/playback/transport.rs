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
        self.live().playing
    }

    pub fn transport_step(&self) -> u64 {
        self.transport().step
    }

    pub fn transport_next(&self) -> u64 {
        self.live().next_step
    }

    /// The remembered loop brackets, as a half-open range of song steps.
    pub fn loop_region(&self) -> Option<(u32, u32)> {
        self.transport().loop_region
    }

    pub fn end_rule(&self) -> EndRule {
        self.project().end
    }

    /// The region the timeline is looping right now, if any.
    pub fn playing_loop(&self) -> Option<(u32, u32)> {
        let (start, len) = self.live().heard_segment().region?;
        Some((start as u32, (start + len) as u32))
    }

    /// Exit any active loop and play the song linearly from the current position.
    pub(in crate::controller::dispatch) fn disable_loop(&mut self) -> Result<Outcome> {
        let now = self.live().next_step;
        let song = self.song_position(now);
        let segment = Segment::new(now, song, None, self.end_rule());
        self.playback
            .session
            .replace_timeline(&self.playback.doc, segment, "song")?;
        self.set_status("Playing the song");
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    /// Clear remembered `[` / `]` loop brackets and return to linear song playback.
    pub(in crate::controller::dispatch) fn clear_loop_region(&mut self) -> Result<Outcome> {
        let out = if self.playing_loop().is_some() {
            self.disable_loop()?
        } else {
            Outcome::default()
        };
        self.playback.session.remember_loop(None);
        self.set_status("Cleared loop points");
        Ok(out)
    }

    /// Loop `region` `(start_step, end_step)` on the timeline.
    ///
    /// - Paused: remaps immediately at `now` (keeping position if inside `region`,
    ///   otherwise snapping to `region.0`).
    /// - Playing inside `region`: remaps immediately at `now` with zero discontinuity.
    /// - Playing outside `region`: schedules `Change::Timeline` on the launch boundary
    ///   entering at `region.0`.
    pub(in crate::controller::dispatch) fn activate_loop(
        &mut self,
        region: (u32, u32),
    ) -> Result<Outcome> {
        let total = self.project().arrangement_steps() as u32;
        ensure!(
            region.0 < total,
            "The loop region starts past the song's end"
        );
        let region = (region.0, region.1.min(total).max(region.0 + 1));
        let start = u64::from(region.0);
        let end = u64::from(region.1);
        let len = end - start;
        let now = self.live().next_step;
        let cur_song = self.song_position_opt(now);
        let bar_map = self.project().bar_map();
        let start_bar = bar_map.bar_at_step(start).bar + 1;
        let end_bar = bar_map.bars_covering(end).max(start_bar);
        let label = format!("Looping bars {start_bar}–{end_bar}");

        let inside = cur_song.filter(|song| (start..end).contains(song));
        if !self.live().playing || inside.is_some() {
            let segment = Segment::new(
                now,
                inside.unwrap_or(start),
                Some((start, len)),
                self.end_rule(),
            );
            self.playback
                .session
                .replace_timeline(&self.playback.doc, segment, "loop")?;
            self.playback.session.remember_loop(Some(region));
            self.set_status(label);
            return Ok(Outcome {
                changed: true,
                ..Outcome::default()
            });
        }

        let at = self
            .live()
            .boundary(self.project(), self.project().timing.launch)?;
        let segment = Segment::new(at, start, Some((start, len)), self.end_rule());
        let pending_id =
            self.playback
                .session
                .schedule_jump(&mut self.playback.doc, segment, label.clone())?;
        self.playback.session.remember_loop(Some(region));
        self.set_status(self.describe_landing(&label, pending_id));
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    /// `\`: loop the remembered region, or else the section under the Arrange
    /// cursor, or else the full song; from a loop, return to linear song playback.
    pub(in crate::controller::dispatch) fn toggle_song_loop(&mut self) -> Result<Outcome> {
        if self.playing_loop().is_some()
            || self
                .live()
                .pending_timeline()
                .is_some_and(|(_, seg)| seg.region.is_some())
        {
            return self.disable_loop();
        }
        let cursor = self.arrange_ui().step;
        let total = self.project().arrangement_steps().max(1) as u32;
        let region = self.transport().loop_region.unwrap_or_else(|| {
            self.placed_section_at(cursor)
                .map_or((0, total), |placed| placed.region())
        });
        self.activate_loop(region)
    }

    pub(in crate::controller::dispatch) fn set_end_rule(
        &mut self,
        end: EndRule,
    ) -> Result<Outcome> {
        self.commit_edit(Edit::SetEndRule { end })?;
        self.set_status(format!(
            "At the end the song will {}",
            match end {
                EndRule::Loop => "loop to the start",
                EndRule::Stop => "stop",
                EndRule::Continue => "keep playing",
            }
        ));
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }
}
