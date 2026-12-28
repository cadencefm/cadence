//! One transport owner (`Transport`) plus song loop & end-rule controls.
//!
//! `\` switches between playing the arrangement and looping a region of it;
//! `[` and `]` in Arrange set the region at the cursor; `Action::SetLoopRegion` takes the exact
//! same path. The song's end rule decides what song playback does at the end.
use super::*;
use cadence_core::music::EndRule;
use cadence_core::timeline::Segment;

/// Where the clock is, which run of playback it belongs to, and the remembered loop.
///
/// Authoritative playback status (`playing`) and trigger clock (`next_step`) live exclusively
/// on [`App::live`] (`cadence_core::live::Performance`) so transport and live performance
/// never duplicate or drift out of sync.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transport {
    /// Last observed transport step on the unbounded ring clock.
    step: u64,
    pass: u64,
    /// Remembered loop brackets `(start_step, end_step)` in song steps.
    pub loop_region: Option<(u32, u32)>,
    /// Saved song state while solo-auditioning from stopped transport:
    /// `(step, next_step, segment)`.
    pub parked: Option<(u64, u64, Segment)>,
}

impl Transport {
    pub fn step(&self) -> u64 {
        self.step
    }

    /// Which uninterrupted run of playback this is. The clock can show the same step again in a
    /// later one.
    pub(crate) fn pass(&self) -> u64 {
        self.pass
    }

    /// Follows the clock while it runs. A clock that went back is in a new run.
    pub(crate) fn follow(&mut self, step: u64) {
        if step < self.step {
            self.pass += 1;
        }
        self.step = step;
    }

    /// Starts a new run from `step`.
    pub(crate) fn restart(&mut self, step: u64) {
        self.pass += 1;
        self.step = step;
    }
}

impl App {
    pub fn playing(&self) -> bool {
        self.session().performance().playing
    }

    pub fn transport_step(&self) -> u64 {
        self.session().transport().step()
    }

    pub fn transport_next(&self) -> u64 {
        self.session().performance().next_step
    }

    /// The remembered loop brackets, as a half-open range of song steps.
    pub fn loop_region(&self) -> Option<(u32, u32)> {
        self.session().transport().loop_region
    }

    pub fn end_rule(&self) -> EndRule {
        self.doc().project().end
    }

    /// The region the timeline is looping right now, if any.
    pub fn playing_loop(&self) -> Option<(u32, u32)> {
        let (start, len) = self.session().performance().heard_segment().region?;
        Some((start as u32, (start + len) as u32))
    }

    /// Exit any active loop and play the song linearly from the current position.
    pub(super) fn disable_loop(&mut self) -> Result<Outcome> {
        let now = self.session().performance().next_step;
        let song = self.song_position(now);
        let segment = Segment::new(now, song, None, self.end_rule());
        let owners = self.owners();
        owners
            .session
            .replace_timeline(owners.doc, segment, "song")?;
        self.set_status("Playing the song");
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    /// Clear remembered `[` / `]` loop brackets and return to linear song playback.
    pub(super) fn clear_loop_region(&mut self) -> Result<Outcome> {
        let out = if self.playing_loop().is_some() {
            self.disable_loop()?
        } else {
            Outcome::default()
        };
        self.session_mut().remember_loop(None);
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
    pub(super) fn activate_loop(&mut self, region: (u32, u32)) -> Result<Outcome> {
        let total = self.doc().project().arrangement_steps() as u32;
        ensure!(
            region.0 < total,
            "The loop region starts past the song's end"
        );
        let region = (region.0, region.1.min(total).max(region.0 + 1));
        let start = u64::from(region.0);
        let end = u64::from(region.1);
        let len = end - start;
        let now = self.session().performance().next_step;
        let cur_song = self.song_position_opt(now);
        let bar_map = self.doc().project().bar_map();
        let start_bar = bar_map.bar_at_step(start).bar + 1;
        let end_bar = bar_map.bars_covering(end).max(start_bar);
        let label = format!("Looping bars {start_bar}–{end_bar}");

        let inside = cur_song.filter(|song| (start..end).contains(song));
        if !self.session().performance().playing || inside.is_some() {
            let segment = Segment::new(
                now,
                inside.unwrap_or(start),
                Some((start, len)),
                self.end_rule(),
            );
            let owners = self.owners();
            owners
                .session
                .replace_timeline(owners.doc, segment, "loop")?;
            self.session_mut().remember_loop(Some(region));
            self.set_status(label);
            return Ok(Outcome {
                changed: true,
                ..Outcome::default()
            });
        }

        let at = self
            .session()
            .performance()
            .boundary(self.doc().project(), self.doc().project().timing.launch)?;
        let segment = Segment::new(at, start, Some((start, len)), self.end_rule());

        let pending_id = self.schedule_jump(segment, label.clone())?;
        self.session_mut().remember_loop(Some(region));
        self.set_status(self.describe_landing(&label, pending_id));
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
                .session()
                .performance()
                .pending_timeline()
                .is_some_and(|(_, seg)| seg.region.is_some())
        {
            return self.disable_loop();
        }
        let cursor = self.workspace().arrange().step;
        let total = self.doc().project().arrangement_steps().max(1) as u32;
        let region = self.session().transport().loop_region.unwrap_or_else(|| {
            self.song_form()
                .at(u64::from(cursor))
                .map_or((0, total), |placed| placed.region())
        });
        self.activate_loop(region)
    }

    pub(super) fn set_end_rule(&mut self, end: EndRule) -> Result<Outcome> {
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
