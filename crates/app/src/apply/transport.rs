//! Transport playback, stop, loop-restart, and bar-cueing action handlers.
use crate::*;

impl App {
    pub(crate) fn apply_play(&mut self, playing: bool) -> Result<Outcome> {
        let mut out = Outcome::default();
        if playing && !self.is_solo_auditioning() {
            let song_len = self.doc().project().arrangement_steps() as u64;
            let now = self.session().performance().next_step;
            if self
                .session()
                .performance()
                .timeline()
                .stop_at(now, song_len)
                .is_some_and(|stop| now >= stop)
            {
                let seg = cadence_core::timeline::Segment::new(now, 0, None, self.end_rule());
                let owners = self.owners();
                owners
                    .session
                    .cue_for_playback(owners.doc, seg, "restart", owners.io)?;
                out.changed = true;
                out.transport.push(TransportIntent::Seek { step: now });
            } else {
                self.ensure_take_open()?;
            }
        }
        if !playing {
            self.handle_recording_on_transport_stop(&mut out);
        }
        self.session_mut().set_playing(playing);
        out.transport.push(TransportIntent::Play { playing });
        Ok(out)
    }

    pub(crate) fn apply_stop(&mut self) -> Result<Outcome> {
        self.stop_pending_browser_audition();
        if self.radial().and_then(|r| r.leader()).is_some_and(|l| {
            matches!(
                l,
                crate::RadialLeader::Go
                    | crate::RadialLeader::Transport
                    | crate::RadialLeader::Window
            )
        }) {
            self.close_radial();
        }
        let mut out = self.release_held();
        self.handle_recording_on_transport_stop(&mut out);
        if self.is_any_auditioning() {
            let stopped = self.stop_audition()?;
            out.merge(stopped);
        }
        out.merge(self.stop_preview_audition_silent());
        let loop_region = self.playing_loop();
        let cur_song = self.song_position_opt(self.session().transport().step());
        if let Some((start, end)) = loop_region.filter(|(start, _)| {
            self.session().performance().playing
                || cur_song != Some(u64::from(*start))
                || self.session().performance().pending_timeline().is_some()
        }) {
            // First Home inside a loop pauses at loop start, preserving loop + overrides.
            let now = self.session().performance().next_step;
            let seg = cadence_core::timeline::Segment::new(
                now,
                u64::from(start),
                Some((u64::from(start), u64::from(end - start))),
                self.end_rule(),
            );
            let owners = self.owners();
            owners
                .session
                .replace_timeline(owners.doc, seg, "loop start")?;
            self.session_mut().set_clock(now, now, false);
            let start_bar = self
                .doc()
                .project()
                .bar_map()
                .bar_at_step(u64::from(start))
                .bar
                + 1;
            self.set_status(format!(
                "Paused at loop start (bar {start_bar}) · stop again to return to song start"
            ));
            out.changed = true;
            out.transport.push(TransportIntent::Play { playing: false });
            out.transport.push(TransportIntent::Seek { step: now });
        } else {
            // Second Home (or first Home with no loop): seal take, clear overrides/loop,
            // return to song start 0 without cutting ringing voices/tails.
            if self
                .radial()
                .is_some_and(|r| r.leader() == Some(crate::RadialLeader::Stage))
            {
                self.close_radial();
            }
            match self.rewind_song()? {
                Err(error) => self.set_status(format!("Stopped · {error:#}")),
                Ok(recording) => self.set_status(recording.after("Stopped · song start")),
            }
            out.changed = true;
            out.transport.push(TransportIntent::Play { playing: false });
            out.transport.push(TransportIntent::Seek { step: 0 });
        }
        Ok(out)
    }

    /// Pause where the song is and end every source that is sounding, however it was started. Their
    /// tails ring on. When the song is already paused, only the sources end, or once none is left,
    /// whatever still rings inside the racks.
    pub(crate) fn pause_and_fade(&mut self) -> Result<Outcome> {
        let mut out = self.release_all_notes();
        self.forget_preview_audition();
        let pauses = self.session().performance().playing;
        if pauses {
            out.merge(self.apply_play(false)?);
        }
        self.set_status(if pauses {
            "Paused · tails ring out"
        } else {
            "Fading what still sounds"
        });
        out.transport
            .push(TransportIntent::FadeSources { or_rings: !pauses });
        Ok(out)
    }

    pub(crate) fn apply_restart_loop(&mut self) -> Result<Outcome> {
        let mut out = self.release_held();
        if self.is_solo_auditioning() {
            self.session_mut().seek(0);
            self.refresh_audio()?;
            self.set_status("Restarted audition · play/pause preserved");
            out.changed = true;
            out.transport.push(TransportIntent::Seek { step: 0 });
            return Ok(out);
        }
        let loop_region = self.playing_loop();
        let target = loop_region.map_or(0, |(start, _)| u64::from(start));
        let region = loop_region.map(|(s, e)| (u64::from(s), u64::from(e - s)));
        let now = self.session().performance().next_step;
        let seg = cadence_core::timeline::Segment::new(now, target, region, self.end_rule());
        let owners = self.owners();
        owners
            .session
            .replace_timeline(owners.doc, seg, "restart")?;
        self.session_mut().seek(now);
        self.set_status("Restarted active loop · play/pause preserved");
        out.changed = true;
        out.transport.push(TransportIntent::Seek { step: now });
        Ok(out)
    }

    pub(crate) fn apply_cue_bar(&mut self, bar: usize) -> Result<Outcome> {
        ensure!(bar < self.doc().project().bars.get(), "Bar out of range");
        let bar_map = self.doc().project().bar_map();
        let target_step = bar_map.bar_start(bar);
        if !self.session().performance().playing || self.is_solo_auditioning() {
            return self.cue_song(target_step as usize, false);
        }
        let now = self.session().performance().next_step;
        let at = bar_map.snap_bar_up(now);
        let seg = cadence_core::timeline::Segment::new(at, target_step, None, self.end_rule());
        let label = format!("Cue bar {}", bar + 1);

        let pending_id = self.schedule_jump(seg, label.clone())?;
        self.set_status(self.describe_landing(&label, pending_id));
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    pub(crate) fn apply_jump_section(
        &mut self,
        section: Id,
        at: Option<cadence_core::material::Boundary>,
    ) -> Result<Outcome> {
        if self.session().is_staging() {
            return self.trigger_section_jump_by_id(section, None);
        }
        self.jump_to_section_id(section, None, at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
            .apply(Action::Audition {
                node: note_node,
                length: None,
            })
            .unwrap();
        assert!(via_cue_bar.is_solo_auditioning());
        assert!(via_cue_bar.playing());
        via_cue_bar.advance(4);

        let bar_out = via_cue_bar.apply(Action::CueBar { bar: 2 }).unwrap();
        assert!(!via_cue_bar.is_solo_auditioning());
        assert!(!via_cue_bar.is_auditioning());
        assert!(!via_cue_bar.playing());
        assert_eq!(via_cue_bar.song_step_heard(), 32);
        assert!(via_cue_bar.session().performance().pending().is_empty());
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
            .apply(Action::Audition {
                node: note_node,
                length: None,
            })
            .unwrap();
        via_cue_song.advance(4);
        let song_out = via_cue_song
            .apply(Action::CueSong {
                step: 32,
                play: false,
            })
            .unwrap();

        assert_eq!(
            via_cue_bar.is_solo_auditioning(),
            via_cue_song.is_solo_auditioning()
        );
        assert_eq!(via_cue_bar.playing(), via_cue_song.playing());
        assert_eq!(
            via_cue_bar.song_step_heard(),
            via_cue_song.song_step_heard()
        );
        assert_eq!(via_cue_bar.status(), via_cue_song.status());
        assert_eq!(bar_out.transport, song_out.transport);
    }
}
