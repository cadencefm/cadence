//! Transport playback, stop, loop-restart, and bar-cueing action handlers.
use crate::*;

impl App {
    pub(super) fn apply_play(&mut self, playing: bool) -> Result<Outcome> {
        let mut out = Outcome::default();
        if playing && !self.is_solo_auditioning() {
            let song_len = self.doc.project().arrangement_steps() as u64;
            let now = self.transport.next_step;
            if self
                .live
                .timeline()
                .stop_at(now, song_len)
                .is_some_and(|stop| now >= stop)
            {
                let seg = cadence_core::timeline::Segment::new(now, 0, None, self.end_rule());
                self.live.set_segment(seg);
                if let Some(take) = &mut self.takes.active {
                    take.record_segment(now, seg, "restart");
                }
                self.refresh_audio()?;
                out.changed = true;
                out.transport.push(TransportIntent::Seek { step: now });
            }
            self.ensure_take_open()?;
        }
        if !playing {
            self.handle_recording_on_transport_stop(&mut out);
        }
        self.transport.playing = playing;
        self.live.playing = playing;
        out.transport.push(TransportIntent::Play { playing });
        Ok(out)
    }

    pub(super) fn apply_stop(&mut self) -> Result<Outcome> {
        self.input.count = None;
        self.stop_pending_browser_audition();
        if matches!(self.input.mode, Mode::Go | Mode::Transport | Mode::Window) {
            self.input.mode = Mode::Normal;
        }
        let mut out = self.release_held();
        self.handle_recording_on_transport_stop(&mut out);
        out.stop_audition = true;
        if self.is_solo_auditioning() {
            let stopped = self.stop_audition()?;
            out.live_notes_off.extend(stopped.live_notes_off);
        } else {
            self.live.audition = None;
        }
        let loop_region = self.playing_loop();
        let cur_song = self.song_position_opt(self.transport.step);
        if let Some((start, end)) = loop_region.filter(|(start, _)| {
            self.transport.playing
                || cur_song != Some(u64::from(*start))
                || self.live.pending_timeline().is_some()
        }) {
            // First Home inside a loop pauses at loop start, preserving loop + overrides.
            self.live.cancel_pending_timeline();
            let now = self.transport.next_step;
            let seg = cadence_core::timeline::Segment::new(
                now,
                u64::from(start),
                Some((u64::from(start), u64::from(end - start))),
                self.end_rule(),
            );
            self.live.set_segment(seg);
            if let Some(take) = &mut self.takes.active {
                take.record_segment(now, seg, "loop start");
            }
            self.transport.step = now;
            self.transport.next_step = now;
            self.transport.playing = false;
            self.live.next_step = now;
            self.live.playing = false;
            self.refresh_audio()?;
            let start_bar = self
                .doc
                .project()
                .bar_map()
                .bar_at_step(u64::from(start))
                .bar
                + 1;
            self.status = format!(
                "Paused at loop start (bar {start_bar}) · Home again for song start · Space resumes"
            );
            out.changed = true;
            out.transport.push(TransportIntent::Play { playing: false });
            out.transport.push(TransportIntent::Seek { step: now });
        } else {
            // Second Home (or first Home with no loop): seal take, clear overrides/loop,
            // return to song start 0 without cutting ringing voices/tails.
            self.follow.clear_anchors();
            self.takes.growing_keeps.clear();
            self.takes.growing_keep_revision = None;
            self.staging = None;
            if self.input.mode == Mode::Stage {
                self.input.mode = Mode::Normal;
            }
            self.finish_active_take()?;
            self.live.active_mut().clear();
            self.live.pending.clear();
            self.sync_flags_from_live()?;
            self.live.audition = None;
            self.live.set_segment(cadence_core::timeline::Segment::new(
                0,
                0,
                None,
                self.end_rule(),
            ));
            self.live.next_step = 0;
            self.live.playing = false;
            self.transport.playing = false;
            self.transport.step = 0;
            self.transport.next_step = 0;
            self.transport.parked = None;
            self.refresh_audio()?;
            self.status = "Stopped · song start · Space resumes".into();
            out.changed = true;
            out.transport.push(TransportIntent::Play { playing: false });
            out.transport.push(TransportIntent::Seek { step: 0 });
        }
        Ok(out)
    }

    pub(super) fn apply_restart_loop(&mut self) -> Result<Outcome> {
        let mut out = self.release_held();
        if self.is_solo_auditioning() {
            self.transport.step = 0;
            self.transport.next_step = 0;
            self.live.next_step = 0;
            self.refresh_audio()?;
            self.status = "Restarted audition · play/pause preserved".into();
            out.changed = true;
            out.transport.push(TransportIntent::Seek { step: 0 });
            return Ok(out);
        }
        self.live.cancel_pending_timeline();
        let loop_region = self.playing_loop();
        let target = loop_region.map_or(0, |(start, _)| u64::from(start));
        let region = loop_region.map(|(s, e)| (u64::from(s), u64::from(e - s)));
        let now = self.transport.next_step;
        let seg = cadence_core::timeline::Segment::new(now, target, region, self.end_rule());
        self.live.set_segment(seg);
        if let Some(take) = &mut self.takes.active {
            take.record_segment(now, seg, "restart");
        }
        self.transport.step = now;
        self.transport.next_step = now;
        self.live.next_step = now;
        self.refresh_audio()?;
        self.status = "Restarted active loop · play/pause preserved".into();
        out.changed = true;
        out.transport.push(TransportIntent::Seek { step: now });
        Ok(out)
    }

    pub(super) fn apply_cue_bar(&mut self, bar: usize) -> Result<Outcome> {
        ensure!(bar < self.doc.project().bars, "Bar out of range");
        let bar_map = self.doc.project().bar_map();
        let target_step = bar_map.bar_start(bar);
        if !self.transport.playing || self.is_solo_auditioning() {
            return self.cue_song(target_step as usize, false);
        }
        let now = self.transport.next_step;
        let at = bar_map.snap_bar_up(now);
        let seg = cadence_core::timeline::Segment::new(at, target_step, None, self.end_rule());
        let label = format!("Cue bar {}", bar + 1);
        let pending_id = self.live.enqueue(
            at,
            cadence_core::live::Change::Timeline { segment: seg },
            label.clone(),
        );
        let landed = self.live.land_due();
        self.record_landed(landed);
        self.refresh_audio()?;
        self.status = self.describe_landing(&label, pending_id);
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    pub(super) fn apply_jump_section(
        &mut self,
        section: Id,
        at: Option<cadence_core::material::Boundary>,
    ) -> Result<Outcome> {
        let Some(boundary) = at else {
            return self.trigger_section_jump_by_id(section, None);
        };
        if self.staging.is_some() {
            return self.trigger_section_jump_by_id(section, None);
        }
        let section_name = self
            .doc
            .project()
            .section(section)
            .context("Section missing")?
            .name
            .clone();
        let target = self.next_instance_of(section).with_context(|| {
            format!("Section '{section_name}' is not placed on the song · place it via the Palette")
        })?;
        let mut out = Outcome::default();
        let mut exited_solo_audition = false;
        if self.is_solo_auditioning() {
            let stopped = self.stop_audition()?;
            out.live_notes_off.extend(stopped.live_notes_off);
            out.changed |= stopped.changed;
            exited_solo_audition = true;
        }
        let looping = self.playing_loop().is_some();
        let start = u64::from(target.start_step);
        let len = u64::from(target.length_steps);
        if looping {
            self.transport.loop_region = Some(target.region());
        }
        let now = self.transport.next_step;
        if !self.transport.playing {
            self.live.cancel_pending_timeline();
            self.arrange_ui.step = target.start_step;
            self.select_at_cursor();
            let segment = cadence_core::timeline::Segment::new(
                now,
                start,
                looping.then_some((start, len)),
                self.end_rule(),
            );
            self.live.set_segment(segment);
            if let Some(take) = &mut self.takes.active {
                take.record_segment(now, segment, &format!("section {}", target.name));
            }
            self.transport.step = now;
            self.transport.next_step = now;
            self.live.next_step = now;
            self.refresh_audio()?;
            self.status = format!("{} · Space plays it", target.name);
            out.changed = true;
            if exited_solo_audition {
                out.transport.push(TransportIntent::Play { playing: false });
            }
            out.transport.push(TransportIntent::Seek { step: now });
            return Ok(out);
        }
        let step_at = self.live.boundary(self.doc.project(), boundary)?.max(now);
        let segment = cadence_core::timeline::Segment::new(
            step_at,
            start,
            looping.then_some((start, len)),
            self.end_rule(),
        );
        self.live.enqueue(
            step_at,
            cadence_core::live::Change::Timeline { segment },
            format!("section {}", target.name),
        );
        let landed = self.live.land_due();
        self.record_landed(landed);
        self.refresh_audio()?;
        let bar = self
            .doc
            .project()
            .bar_map()
            .bar_at_step(self.song_position(step_at))
            .bar
            + 1;
        self.status = format!("{} at bar {bar}", target.name);
        out.changed = true;
        Ok(out)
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
        assert!(via_cue_bar.live.pending.is_empty());
        assert!(bar_out.changed);
        assert!(bar_out
            .transport
            .contains(&TransportIntent::Play { playing: false }));
        assert!(bar_out
            .transport
            .iter()
            .any(|t| matches!(t, TransportIntent::Seek { .. })));
        assert!(
            via_cue_bar.status.contains("003.1.1"),
            "unexpected status: {}",
            via_cue_bar.status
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
        assert_eq!(via_cue_bar.status, via_cue_song.status);
        assert_eq!(bar_out.transport, song_out.transport);
    }
}
