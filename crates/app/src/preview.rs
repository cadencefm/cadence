//! Pattern audition (solo when stopped, layered on the launch boundary when
//! playing), off-timeline preview audition SPOT, cueing, single-note audition,
//! and unified transport observation.
use super::*;
use cadence_core::sampler::SamplePreview;
use cadence_core::timeline::Segment;

/// Single-point-of-truth audition stop hint advertised across all audition banners.
pub const AUDITION_STOP_HINT: &str = "A / Esc stops";

/// Identifies what off-timeline preview sound is currently active so pressing `A`
/// again on the exact same target toggles it off while moving to another preset,
/// zone, sample, or slice starts the new preview cleanly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PreviewAuditionTarget {
    InstrumentNote {
        instrument_id: Id,
        zone_id: Option<u16>,
        preset_id: Option<String>,
        midi: u8,
    },
    SampleSlice {
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
        start_frame: usize,
        end_frame: usize,
    },
    BrowserSample {
        path: PathBuf,
    },
    WorkflowPreset {
        preset_id: Option<String>,
        midi: u8,
    },
    RackNote {
        midi: u8,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct PreviewAuditionState {
    pub(crate) target: PreviewAuditionTarget,
    pub(crate) badge_label: String,
    pub(crate) status_banner: String,
    pub(crate) expected_generation: Option<u32>,
    pub(crate) observed_by_engine: bool,
    pub(crate) start_snapshot_generation: u32,
}

#[inline]
fn audition_gen_reached(observed: u32, expected: u32) -> bool {
    observed.wrapping_sub(expected) < (u32::MAX / 2)
}

impl App {
    /// Observe a full live [`cadence_core::runtime::AudioSnapshot`]: transport position
    /// advancement, pending landing, take recording, Follow, audition completion, and
    /// edge-triggered stream health alerts.
    pub fn observe_snapshot(&mut self, snapshot: &cadence_core::runtime::AudioSnapshot) -> Outcome {
        let out = self.observe_transport(
            snapshot.absolute_step,
            snapshot.next_step,
            snapshot.playing,
            snapshot.pending,
        );
        self.observe_preview_audition(snapshot);
        self.observe_audio_health(&snapshot.health);
        self.observe_audio_recording(snapshot);
        out
    }

    fn observe_preview_audition(&mut self, snapshot: &cadence_core::runtime::AudioSnapshot) {
        self.last_audition_generation = snapshot.audition_generation;
        let Some(preview) = &mut self.preview_audition else {
            return;
        };
        let expected_reached = match preview.expected_generation {
            Some(expected) => audition_gen_reached(snapshot.audition_generation, expected),
            None => snapshot.audition_generation != preview.start_snapshot_generation,
        };
        if snapshot.audition_active {
            if preview.expected_generation.is_none() || expected_reached {
                preview.observed_by_engine = true;
            }
            return;
        }
        let finished = match preview.expected_generation {
            Some(_) => expected_reached,
            None => preview.observed_by_engine || expected_reached,
        };
        if finished {
            let banner = preview.status_banner.clone();
            self.preview_audition = None;
            if !banner.is_empty() && self.status == banner {
                self.status.clear();
            }
        }
    }

    /// Record the monotonic audio-runtime generation assigned when a preview audition
    /// request was enqueued, preventing async `observe_snapshot` races before the audio
    /// thread has polled the request.
    pub fn note_audition_generation(&mut self, generation: u32) {
        if let Some(preview) = &mut self.preview_audition {
            preview.expected_generation = Some(generation);
        }
    }

    /// Clear pending UI preview state when the audio host fails to enqueue an audition command.
    pub fn clear_failed_preview_audition(&mut self) {
        if let Some(preview) = self.preview_audition.take() {
            if !preview.status_banner.is_empty() && self.status == preview.status_banner {
                self.status.clear();
            }
        }
    }

    pub(crate) fn preview_audition_instrument(&self) -> Option<Id> {
        match self.preview_audition.as_ref().map(|p| &p.target) {
            Some(PreviewAuditionTarget::InstrumentNote { instrument_id, .. })
            | Some(PreviewAuditionTarget::SampleSlice { instrument_id, .. }) => {
                Some(*instrument_id)
            }
            _ => None,
        }
    }

    pub(crate) fn audition_badge(&self) -> Option<String> {
        if let Some(aud) = self.live.audition {
            return Some(if aud.solo {
                "AUDITION · SOLO".into()
            } else {
                "AUDITION · LIVE".into()
            });
        }
        self.preview_audition
            .as_ref()
            .map(|p| p.badge_label.clone())
    }

    /// Stop only off-timeline preview audition (and cancel any pending async browser audition)
    /// while preserving song transport and any active pattern audition.
    pub(crate) fn stop_preview_audition(&mut self) -> Outcome {
        let out = self.stop_preview_audition_silent();
        self.status = "Stopped audition".into();
        out
    }

    /// Stop off-timeline preview audition and cancel pending browser audition without
    /// overwriting `self.status`.
    pub(crate) fn stop_preview_audition_silent(&mut self) -> Outcome {
        self.preview_audition = None;
        self.stop_pending_browser_audition();
        Outcome {
            audition: Some(AuditionCommand::Stop),
            ..Outcome::default()
        }
    }

    /// `Space` handler: when stopped with an active preview audition, stops the preview cleanly
    /// instead of launching song playback; otherwise toggles transport play/pause normally.
    pub(crate) fn toggle_play_or_stop_preview(&mut self) -> Result<Outcome> {
        if !self.transport.playing && self.has_preview_audition() {
            return Ok(self.stop_preview_audition());
        }
        self.apply(Action::Play {
            playing: !self.transport.playing,
        })
    }

    fn install_preview_state(
        &mut self,
        target: PreviewAuditionTarget,
        badge_label: String,
        status_banner: String,
    ) {
        self.preview_audition = Some(PreviewAuditionState {
            target,
            badge_label,
            status_banner: status_banner.clone(),
            expected_generation: None,
            observed_by_engine: false,
            start_snapshot_generation: self.last_audition_generation,
        });
        if !status_banner.is_empty() {
            self.status = status_banner;
        }
    }

    /// Toggle an off-timeline instrument note preview (used by Rack, Zones, Preset Browser).
    pub(crate) fn toggle_instrument_preview(
        &mut self,
        instrument_id: Id,
        zone_id: Option<u16>,
        preset_id: Option<String>,
        midi: u8,
        velocity: f32,
        label: String,
    ) -> Result<Outcome> {
        let target = PreviewAuditionTarget::InstrumentNote {
            instrument_id,
            zone_id,
            preset_id,
            midi,
        };
        if self
            .preview_audition
            .as_ref()
            .is_some_and(|p| p.target == target)
        {
            return Ok(self.stop_preview_audition());
        }
        let mut out = if self.live.audition.is_some() {
            self.stop_audition()?
        } else {
            Outcome::default()
        };
        self.stop_pending_browser_audition();
        let status = format!("Audition {label} · {AUDITION_STOP_HINT}");
        self.install_preview_state(target, format!("AUDITION · {label}"), status);
        out.audition = Some(AuditionCommand::InstrumentNote {
            instrument_id,
            midi,
            velocity,
        });
        Ok(out)
    }

    /// Toggle an off-timeline sample/slice preview (used by Sample Deck and Sample Browser).
    pub(crate) fn toggle_sample_preview(
        &mut self,
        target: PreviewAuditionTarget,
        spec: SamplePreview,
        label: String,
    ) -> Result<Outcome> {
        if self
            .preview_audition
            .as_ref()
            .is_some_and(|p| p.target == target)
        {
            return Ok(self.stop_preview_audition());
        }
        self.start_sample_preview(target, spec, label)
    }

    /// Start an off-timeline sample/slice preview unconditionally (e.g., async decode completion).
    pub(crate) fn start_sample_preview(
        &mut self,
        target: PreviewAuditionTarget,
        spec: SamplePreview,
        label: String,
    ) -> Result<Outcome> {
        let mut out = if self.live.audition.is_some() {
            self.stop_audition()?
        } else {
            Outcome::default()
        };
        self.stop_pending_browser_audition();
        let status = format!("Auditioning {label} · {AUDITION_STOP_HINT}");
        self.install_preview_state(target, format!("AUDITION · {label}"), status);
        out.audition = Some(AuditionCommand::Sample(spec));
        Ok(out)
    }

    /// Toggle an off-timeline Rack patch preview (used by Workflow preset audition).
    pub(crate) fn toggle_rack_preview(
        &mut self,
        target: PreviewAuditionTarget,
        patch: RackPatch,
        midi: u8,
        velocity: f32,
        label: String,
    ) -> Result<Outcome> {
        if self
            .preview_audition
            .as_ref()
            .is_some_and(|p| p.target == target)
        {
            return Ok(self.stop_preview_audition());
        }
        let mut out = if self.live.audition.is_some() {
            self.stop_audition()?
        } else {
            Outcome::default()
        };
        self.stop_pending_browser_audition();
        let status = format!("Audition {label} · {AUDITION_STOP_HINT}");
        self.install_preview_state(target, format!("AUDITION · {label}"), status);
        out.audition = Some(AuditionCommand::Rack {
            patch,
            midi,
            velocity,
        });
        Ok(out)
    }

    /// Fire a transient note audition (during step editing or fallback Jam without instruments)
    /// while keeping `preview_audition` synchronized without overwriting the caller's edit status.
    pub(crate) fn start_transient_note_audition(
        &mut self,
        out: &mut Outcome,
        instrument_id: Option<Id>,
        midi: u8,
        velocity: f32,
    ) {
        self.stop_pending_browser_audition();
        if let Some(id) = instrument_id {
            let name = self
                .instrument(id)
                .map_or_else(|| format!("Inst #{id}"), |i| i.name.clone());
            self.install_preview_state(
                PreviewAuditionTarget::InstrumentNote {
                    instrument_id: id,
                    zone_id: None,
                    preset_id: None,
                    midi,
                },
                format!(
                    "AUDITION · {name} ({})",
                    cadence_core::music::note_name(midi)
                ),
                String::new(),
            );
            out.audition = Some(AuditionCommand::InstrumentNote {
                instrument_id: id,
                midi,
                velocity,
            });
        } else {
            self.install_preview_state(
                PreviewAuditionTarget::RackNote { midi },
                format!("AUDITION · {}", cadence_core::music::note_name(midi)),
                String::new(),
            );
            out.audition = Some(AuditionCommand::Rack {
                patch: self.preview_patch.clone(),
                midi,
                velocity,
            });
        }
    }

    /// The engine's transport each frame. Lands pending changes, records takes,
    /// keeps the ring ahead of the playhead, and updates Follow observation.
    pub fn observe_transport(
        &mut self,
        step: u64,
        next_step: u64,
        playing: bool,
        pending: bool,
    ) -> Outcome {
        if pending {
            return Outcome::default();
        }
        let was_playing = self.transport.playing;
        self.transport.step = step;
        self.transport.next_step = next_step;
        self.transport.playing = playing;
        self.live.playing = playing;
        self.live.next_step = next_step;
        let landed = self.live.land_due();
        self.record_landed(landed);
        if let Some(take) = &mut self.takes.active {
            take.advance_to(next_step);
        }
        let mut out = Outcome::default();
        if playing && !self.takes.growing_keeps.is_empty() && self.grow_active_keeps() {
            out.changed = true;
        }
        if was_playing && !playing && !self.is_solo_auditioning() {
            let song_len = self.doc.project().arrangement_steps() as u64;
            if self
                .live
                .timeline()
                .stop_at(next_step, song_len)
                .is_some_and(|stop| next_step >= stop)
            {
                self.takes.growing_keeps.clear();
                self.takes.growing_keep_revision = None;
                let _ = self.finish_active_take();
            }
        }
        if self.live.needs_extension() {
            match self.refresh_audio() {
                Ok(()) => out.changed = true,
                Err(error) => self.status = format!("Live: {error:#}"),
            }
        }
        self.observe_follow(step);
        out
    }

    pub(super) fn observe_follow(&mut self, step: u64) {
        if self.follow.active() {
            let visible_bars = self.arrange_visible_bars();
            let _ = self.arrange_view_page(step, visible_bars);
        }
        if self.follow.active()
            && self.workspace() == Workspace::Pattern
            && !self.view_state.deck_zoomed
        {
            if let Some(request) = self.playback_request(step) {
                let live = cadence_core::playback::LiveProjection {
                    transport_step: step,
                    segment: Some(self.live.timeline().segment_at(step)),
                    active: self.live.active(),
                    audition: self.live.audition,
                };
                let _ =
                    self.follow
                        .observe_live(self.doc.project(), self.doc.flags(), live, request);
            }
        }
    }

    pub fn inspect_assets(&self) -> serde_json::Value {
        serde_json::json!({"ready":self.ready(),"issues":self.sample_issues(),"required":self.required_sample_issues(),"repair":"Select an instrument, press B to assign a sample, then press r in Sample Assets (or Reload Project Samples in Palette)"})
    }

    pub fn inspect(&self, node: Option<Id>) -> serde_json::Value {
        let id = node.or(self.selected_node);
        let material = id.and_then(|id| self.node(id));
        let preview = id.map(|id| {
            self.doc
                .project()
                .preview_node(id, self.cursor as i64, 16)
                .map_err(|e| e.to_string())
        });
        serde_json::json!({
            "node": material,
            "period": id.and_then(|id| self.doc.project().node_period(id).ok()),
            "dependencies": id.and_then(|id| self.doc.project().dependencies(id).ok()),
            "consumers": id.map(|id| self.consumers(id)),
            "preview": preview,
            "placement": self.selected_placement.and_then(|id| self.placement(id).map(|(_, p)| p)),
            "lane": self.selected_lane.and_then(|id| self.lane(id)),
            "instrument": self.selected_instrument_object(),
            "scope": self.scope,
            "modulations": self.doc.project().modulations,
            "ducks": self.doc.project().ducks,
            "required_instrument_ids": self.doc.compiled().required_instrument_ids,
        })
    }

    /// Cue song step `step` (preserving active overrides and ringing voices/tails).
    pub(super) fn cue_song(&mut self, step: usize, play: bool) -> Result<Outcome> {
        self.cue_song_with_region(step, play, None)
    }

    /// Cue song step `step` while optionally preserving an active loop `region` (`(start, len)`).
    pub(super) fn cue_song_with_region(
        &mut self,
        step: usize,
        play: bool,
        region: Option<(u64, u64)>,
    ) -> Result<Outcome> {
        ensure!(
            step < self.doc.project().arrangement_steps(),
            "Song step out of range"
        );
        let mut out = Outcome::default();
        if self.is_solo_auditioning() {
            let stopped = self.stop_audition()?;
            out.merge(stopped);
        }
        out.live_notes_off
            .extend(self.release_held().live_notes_off);
        let playing = play || self.transport.playing;
        self.live.cancel_pending_timeline();
        let now = self.transport.next_step;
        let segment = Segment::new(now, step as u64, region, self.end_rule());
        self.live.set_segment(segment);
        if let Some(take) = &mut self.takes.active {
            take.record_segment(now, segment, "cue");
        }
        if playing {
            self.ensure_take_open()?;
        }
        self.transport.step = now;
        self.transport.next_step = now;
        self.transport.playing = playing;
        self.live.next_step = now;
        self.live.playing = playing;
        self.refresh_audio()?;
        out.changed = true;
        out.transport.push(TransportIntent::Seek { step: now });
        out.transport.push(TransportIntent::Play { playing });
        let pos = self.doc.project().bar_map().format_pos(step as u64);
        self.status = format!(
            "{} song at {pos} · Arrange cursor unchanged",
            if playing { "Playing" } else { "Cued" },
        );
        Ok(out)
    }

    /// Verify that all sample buffers referenced by `instrument_id` (across every
    /// `Sampler` module in every `RackZone`) are assigned, loaded, and ready.
    pub(crate) fn instrument_samples_ready(&self, instrument_id: Id) -> Result<()> {
        let Some(inst) = self.instrument(instrument_id) else {
            return Ok(());
        };
        let zone_count = inst.rack.zones.len();
        for (zone_id, zone, mod_id, smp) in inst.rack.sampler_modules() {
            if smp.path.is_none() {
                if zone_count <= 1 {
                    bail!(
                        "Rack '{}' has no sample assigned · press B to assign a WAV",
                        inst.name
                    );
                }
                bail!(
                    "Rack '{}' zone '{}' has no sample assigned · press B to assign a WAV",
                    inst.name,
                    zone.name
                );
            }
            let key = module_sample_key(instrument_id, zone_id, mod_id);
            ensure!(
                self.assets.samples.contains_key(&key),
                "Rack '{}' zone '{}' sample is unavailable",
                inst.name,
                zone.name
            );
        }
        Ok(())
    }

    /// Audition a note node in context using the active instrument.
    pub(super) fn start_audition(&mut self, node: Id, length: Option<usize>) -> Result<Outcome> {
        let instrument = self
            .active_instrument()
            .filter(|id| self.instrument(*id).is_some())
            .unwrap_or(AUDITION_INSTRUMENT_ID);
        self.start_audition_on(node, instrument, length)
    }

    /// Audition a note node through an explicit `instrument` ID:
    /// - Stopped: plays alone from step 0 with transport parked, restoring on stop.
    /// - Playing: joins over the live mix on the launch boundary without
    ///   disturbing any other instrument, take, or override.
    pub(super) fn start_audition_on(
        &mut self,
        node: Id,
        instrument: Id,
        length: Option<usize>,
    ) -> Result<Outcome> {
        ensure!(
            self.doc.project().node_type(node)? == NodeType::Notes,
            "Rhythm/value sources need a note-producing derivation to audition"
        );
        let period = self.node_period(node);
        let length = length.unwrap_or(period.min(material::MAX_LITERAL_STEPS));
        ensure!(
            (1..=material::MAX_LITERAL_STEPS).contains(&length),
            "Audition range must be 1..1024 steps"
        );
        self.instrument_samples_ready(instrument)?;
        self.preview_audition = None;
        self.stop_pending_browser_audition();
        if !self.transport.playing || self.is_solo_auditioning() {
            if self.transport.parked.is_none() {
                self.transport.parked = Some((
                    self.transport.step,
                    self.transport.next_step,
                    self.live.heard_segment(),
                ));
            }
            self.live.audition = Some(Audition {
                node,
                instrument,
                anchor: 0,
                length,
                solo: true,
            });
            self.transport.step = 0;
            self.transport.next_step = 0;
            self.transport.playing = true;
            self.live.next_step = 0;
            self.live.playing = true;
            self.refresh_audio()?;
            self.status = format!("AUDITION (SOLO) · {length} steps · {AUDITION_STOP_HINT}");
            let mut out = self.release_held();
            out.changed = true;
            out.audition = Some(AuditionCommand::Stop);
            out.transport.push(TransportIntent::Seek { step: 0 });
            out.transport.push(TransportIntent::Play { playing: true });
            Ok(out)
        } else {
            let anchor = self
                .live
                .boundary(self.doc.project(), self.doc.project().timing.launch)?;
            self.live.audition = Some(Audition {
                node,
                instrument,
                anchor,
                length,
                solo: false,
            });
            self.refresh_audio()?;
            self.status = format!(
                "AUDITION (LIVE) · {length} steps · joins at {} · {AUDITION_STOP_HINT}",
                self.transport_step_position_label(anchor)
            );
            Ok(Outcome {
                changed: true,
                audition: Some(AuditionCommand::Stop),
                ..Outcome::default()
            })
        }
    }

    pub(super) fn stop_audition(&mut self) -> Result<Outcome> {
        self.stop_pending_browser_audition();
        let had_preview = self.preview_audition.take().is_some();
        let Some(aud) = self.live.audition.take() else {
            if had_preview {
                self.status = "Stopped audition".into();
                return Ok(Outcome {
                    audition: Some(AuditionCommand::Stop),
                    ..Outcome::default()
                });
            }
            return Ok(Outcome::default());
        };
        let mut out = self.release_held();
        out.audition = Some(AuditionCommand::Stop);
        if aud.solo {
            let (step, next_step, segment) =
                self.transport
                    .parked
                    .take()
                    .unwrap_or((0, 0, self.live.heard_segment()));
            self.transport.step = step;
            self.transport.next_step = next_step;
            self.transport.playing = false;
            self.live.next_step = next_step;
            self.live.playing = false;
            self.live.set_segment(segment);
            self.refresh_audio()?;
            out.changed = true;
            out.transport.push(TransportIntent::Play { playing: false });
            out.transport.push(TransportIntent::Seek { step });
            self.status = "Stopped audition · returned to song".into();
        } else {
            self.refresh_audio()?;
            out.changed = true;
            self.status = "Stopped audition · live playback continues".into();
        }
        Ok(out)
    }

    /// Re-validate an active audition after a document edit or undo/redo; stop
    /// cleanly if its node or sample disappeared.
    pub(super) fn validate_active_audition(&mut self, out: &mut Outcome) -> Result<()> {
        let Some(aud) = self.live.audition else {
            return Ok(());
        };
        let node_ok = self
            .doc
            .project()
            .node_type(aud.node)
            .is_ok_and(|t| t == NodeType::Notes);
        let instrument_ok = if self.instrument(aud.instrument).is_some() {
            self.instrument_samples_ready(aud.instrument).is_ok()
        } else {
            aud.instrument == AUDITION_INSTRUMENT_ID
        };
        if !node_ok || !instrument_ok {
            let stopped = self.stop_audition()?;
            out.merge(stopped);
            self.status = "Edit applied · audition ended".into();
        }
        Ok(())
    }

    pub(super) fn audition_current(&mut self) -> Result<Outcome> {
        let events = self.current_notes()?;
        if events.is_empty() {
            return Ok(Outcome::default());
        }
        let voices = crate::editing::step_voices_sorted(self.doc.project(), &events);
        let Some(voice) = voices.get(self.note_voice).or_else(|| voices.first()) else {
            return Ok(Outcome::default());
        };
        let (midi, velocity) = (voice.midi, voice.velocity);
        if let Some(id) = self.selected_instrument {
            self.instrument_samples_ready(id)?;
        }
        let mut out = Outcome::default();
        self.start_transient_note_audition(&mut out, self.selected_instrument, midi, velocity);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Boundary;

    #[test]
    fn live_audition_status_reports_song_bar_position_after_cue() {
        let mut project = Project::demo();
        project.bars = 32;
        project.timing.launch = Boundary::Bar;
        project.timing.late_tolerance_steps = 0;
        let node = project.lanes[0].placements[0].node;
        let instrument = project.lanes[0].instrument;
        let mut app = App::new_in_memory(project, "audition-song-bar.json".into()).unwrap();

        // Cue to song bar 17 (step 256) and advance 4 steps while raw transport is still in bar 1.
        app.apply(Action::CueSong {
            step: 16 * 16,
            play: true,
        })
        .unwrap();
        app.advance(4);

        app.start_audition_on(node, instrument, None).unwrap();
        assert!(
            app.status.contains("joins at 018.1.1"),
            "live audition must report song bar 018.1.1 (not raw transport bar 002.1.1), got: {}",
            app.status
        );
        assert!(
            app.status.contains(AUDITION_STOP_HINT),
            "audition banner must advertise {AUDITION_STOP_HINT}, got: {}",
            app.status
        );
    }

    #[test]
    fn preview_audition_survives_async_snapshot_race_toggles_and_clears_on_completion() {
        let mut app = App::new_in_memory(Project::demo(), "preview-race.json".into()).unwrap();
        let inst_id = app.project().instruments[0].id;
        app.open_instrument(inst_id).unwrap();

        // 1. Pressing A starts preview audition with AUDITION_STOP_HINT and chrome badge.
        let out = app.press_keys(["A"]).unwrap().pop().unwrap();
        assert!(out
            .audition
            .as_ref()
            .is_some_and(|c| c.is_instrument_note()));
        assert!(app.has_preview_audition());
        assert!(app.is_any_auditioning());
        assert!(app.has_pending_or_active_audition());
        assert!(app.status.contains(AUDITION_STOP_HINT));
        let fv = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "");
        assert!(fv.chrome.audition_badge.is_some());

        // 2. Async race: host notes expected_generation = 1, then pre-dispatch snapshot arrives
        //    with audition_active = false & audition_generation = 0. Must NOT wipe preview_audition!
        app.note_audition_generation(1);
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            audition_active: false,
            audition_generation: 0,
            ..cadence_core::runtime::AudioSnapshot::default()
        });
        assert!(app.has_preview_audition());

        // 3. Engine starts playing gen 1 -> stays active.
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            audition_active: true,
            audition_generation: 1,
            ..cadence_core::runtime::AudioSnapshot::default()
        });
        assert!(app.has_preview_audition());

        // 4. Engine finishes natural release on gen 1 -> clears preview_audition & status banner!
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            audition_active: false,
            audition_generation: 1,
            ..cadence_core::runtime::AudioSnapshot::default()
        });
        assert!(!app.has_preview_audition());
        assert!(app.status.is_empty());

        // 5. Pressing A twice on the same target toggles audition off cleanly.
        app.press_keys(["A"]).unwrap();
        assert!(app.has_preview_audition());
        let stop_out = app.press_keys(["A"]).unwrap().pop().unwrap();
        assert!(stop_out.audition.as_ref().is_some_and(|c| c.is_stop()));
        assert!(!app.has_preview_audition());
    }

    #[test]
    fn space_stops_preview_audition_and_a_stops_after_focus_switch() {
        let mut app = App::new_in_memory(Project::demo(), "preview-controls.json".into()).unwrap();
        let inst_id = app.project().instruments[0].id;
        app.open_instrument(inst_id).unwrap();

        // Space while stopped during active preview audition stops the preview instead of playing.
        app.press_keys(["A"]).unwrap();
        assert!(app.has_preview_audition());
        let space_out = app.press_keys([" "]).unwrap().pop().unwrap();
        assert!(space_out.audition.as_ref().is_some_and(|c| c.is_stop()));
        assert!(!app.has_preview_audition());
        assert!(!app.playing());

        // Switching focus to Mixer and pressing A stops active preview audition cleanly.
        app.open_instrument(inst_id).unwrap();
        app.press_keys(["A"]).unwrap();
        assert!(app.has_preview_audition());
        app.press_keys(["g", "m"]).unwrap();
        let stop_out = app.press_keys(["A"]).unwrap().pop().unwrap();
        assert!(stop_out.audition.as_ref().is_some_and(|c| c.is_stop()));
        assert!(!app.has_preview_audition());
    }

    #[test]
    fn alt_chords_do_not_preempt_picker_and_zero_bar_take_and_nan_input_scope_are_safe() {
        let mut app = App::new_in_memory(Project::demo(), "modal-guards.json".into()).unwrap();
        // Open Mixer add picker (`gm` then `a`) and send Alt+Enter / Alt+m.
        app.press_keys(["g", "m", "a"]).unwrap();
        assert!(app.picker_view().is_some());
        app.press_keys(["Alt+Enter", "Alt+m"]).unwrap();
        assert!(
            app.picker_view().is_some(),
            "Alt chords must not preempt an open Picker modal"
        );
        app.press_keys(["Esc"]).unwrap();
        assert!(app.picker_view().is_none());

        // Zero-bar take with range marks must not underflow/panic in TakeDeckView.
        let take = cadence_core::take::Take {
            header: cadence_core::take::TakeHeader {
                take: cadence_core::take::TAKE_VERSION,
                title: app.project().title.clone(),
                start_step: 0,
                active: Vec::new(),
                project: Box::new(app.project().clone()),
                flags: app.flags().clone(),
                segment: None,
            },
            events: Vec::new(),
            end_step: 0,
        };
        assert_eq!(take.bars(), 1);
        app.takes.last = Some(take);
        app.takes.mark_start = Some(0);
        app.takes.mark_end = Some(2);
        app.open_deck(DeckKind::Take).unwrap();
        let snap = cadence_core::runtime::AudioSnapshot {
            input: cadence_core::runtime::AudioInputTelemetry {
                status: cadence_core::runtime::AudioInputStatus::Running,
                ..cadence_core::runtime::AudioInputTelemetry::default()
            },
            input_waveform: vec![f32::NAN, f32::INFINITY, -f32::INFINITY, 0.25],
            ..cadence_core::runtime::AudioSnapshot::default()
        };
        let fv = app.frame_view(&snap, "");
        assert!(fv.decks.iter().any(|d| d.kind == DeckKind::Take));

        // SampleDeckView sanitizes non-finite `input_waveform` values before GPU upload.
        let mut proj = Project::empty();
        proj.mixer.channels.push(cadence_core::mixer::Channel::new(
            1,
            cadence_core::mixer::ChannelKind::Audio,
            "Smp",
        ));
        proj.instruments
            .push(cadence_core::material::InstrumentInstance {
                id: 1,
                name: "Smp".into(),
                channel: 1,
                rack: RackPatch::default_sampler(),
            });
        let mut smp_app = App::new_in_memory(proj, "nan-scope.json".into()).unwrap();
        smp_app.open_deck(DeckKind::Sample).unwrap();
        let fv_smp = smp_app.frame_view(&snap, "");
        let sample_deck = fv_smp
            .decks
            .iter()
            .find_map(|d| match &d.view {
                crate::view::DeckView::Sample(v) => Some(v),
                _ => None,
            })
            .expect("Sample deck must project");
        assert!(sample_deck
            .record_monitor
            .as_ref()
            .expect("record monitor present")
            .live_scope
            .iter()
            .all(|s| s.is_finite()));
    }
}
