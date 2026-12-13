//! Plan the playhead movement before changing an audible window.
use super::Playback;
use cadence_core::timeline::Segment;

/// The clock reported by the engine and the clock advanced by a script
/// trigger the same landing and journal logic.
#[derive(Clone, Copy)]
pub(in crate::controller::dispatch) struct Observation {
    pub(in crate::controller::dispatch) step: u64,
    pub(in crate::controller::dispatch) next: u64,
    pub(in crate::controller::dispatch) playing: bool,
}

impl Playback {
    /// Advance by the requested sixteenths, respecting a stopping end rule.
    pub(in crate::controller::dispatch) fn advance(&self, steps: u64) -> Option<Observation> {
        let performance = self.performance();
        if !performance.playing || steps == 0 {
            return None;
        }
        let target = performance.next_step.saturating_add(steps);
        let stop = self.stop_step().filter(|&stop| target >= stop);
        Some(match stop {
            Some(step) => Observation {
                step,
                next: step,
                playing: false,
            },
            None => Observation {
                step: target.saturating_sub(1),
                next: target,
                playing: true,
            },
        })
    }

    pub(super) fn stop_step(&self) -> Option<u64> {
        if self.is_solo_auditioning() {
            return None;
        }
        self.performance().timeline().stop_at(
            self.performance().next_step,
            self.document().project().arrangement_steps() as u64,
        )
    }

    /// The first Stop inside a loop parks at its start. A second Stop seals
    /// the take and returns to the start of the song.
    pub(super) fn loop_stop(&self) -> Option<Segment> {
        let (start, end) = self.playing_loop()?;
        if !self.playing()
            && self.song_position_opt(self.transport().step) == Some(u64::from(start))
            && self.performance().pending_timeline().is_none()
        {
            return None;
        }
        Some(Segment::new(
            self.transport_next(),
            start.into(),
            Some((start.into(), (end - start).into())),
            self.end_rule(),
        ))
    }

    pub(super) fn restart_segment(&self) -> Segment {
        let region = self
            .playing_loop()
            .map(|(start, end)| (u64::from(start), u64::from(end - start)));
        Segment::new(
            self.transport_next(),
            region.map_or(0, |(start, _)| start),
            region,
            self.end_rule(),
        )
    }
}
#[cfg(test)]
mod tests {
    use crate::{App, TransportIntent};
    use cadence_core::material::{NodeType, Project};

    #[test]
    fn apply_cue_bar_exits_solo_audition_symmetrically_with_cue_song() {
        let project = Project::demo();
        let note_node = project
            .nodes
            .iter()
            .find(|n| project.node_type(n.id).ok() == Some(NodeType::Notes))
            .expect("demo note node")
            .id;

        let mut via_cue_bar =
            App::new_in_memory(project.clone(), "cue-bar-audition.json".into()).unwrap();
        via_cue_bar
            .live(crate::LiveOp::Audition {
                node: note_node,
                length: None,
            })
            .unwrap();
        assert!(via_cue_bar.playback().is_solo_auditioning());
        assert!(via_cue_bar.playback().playing());
        via_cue_bar
            .live(crate::LiveOp::Advance { steps: 4 })
            .unwrap();

        let bar_out = via_cue_bar.live(crate::LiveOp::CueBar { bar: 2 }).unwrap();
        assert!(!via_cue_bar.playback().is_solo_auditioning());
        assert!(!via_cue_bar.playback().is_any_auditioning());
        assert!(!via_cue_bar.playback().playing());
        assert_eq!(via_cue_bar.playback().song_step_heard(), 32);
        assert!(via_cue_bar.playback().performance().pending().is_empty());
        assert!(bar_out.changed);
        assert!(bar_out
            .transport
            .contains(&TransportIntent::Play { playing: false }));
        assert!(bar_out
            .transport
            .iter()
            .any(|t| matches!(t, TransportIntent::Seek { .. })));
        assert!(
            via_cue_bar.status().contains("003.1.1"),
            "unexpected status: {}",
            via_cue_bar.status()
        );

        let mut via_cue_song =
            App::new_in_memory(project, "cue-song-audition.json".into()).unwrap();
        via_cue_song
            .live(crate::LiveOp::Audition {
                node: note_node,
                length: None,
            })
            .unwrap();
        via_cue_song
            .live(crate::LiveOp::Advance { steps: 4 })
            .unwrap();
        let song_out = via_cue_song
            .live(crate::LiveOp::CueSong {
                step: 32,
                play: false,
            })
            .unwrap();

        assert_eq!(
            via_cue_bar.playback().is_solo_auditioning(),
            via_cue_song.playback().is_solo_auditioning()
        );
        assert_eq!(
            via_cue_bar.playback().playing(),
            via_cue_song.playback().playing()
        );
        assert_eq!(
            via_cue_bar.playback().song_step_heard(),
            via_cue_song.playback().song_step_heard()
        );
        assert_eq!(via_cue_bar.status(), via_cue_song.status());
        assert_eq!(bar_out.transport, song_out.transport);
    }
}
