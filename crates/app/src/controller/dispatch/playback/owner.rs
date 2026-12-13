use super::*;
use crate::controller::dispatch::zones::{ZoneAddition, ZoneEdit};
use crate::live_session::{LiveUpdate, MixFlag, SwitchIntent};
use cadence_core::follow::{FollowMode, FollowState};
use cadence_core::playback::{LiveProjection, PlaybackRequest};
use cadence_core::timeline::Segment;

/// A rejected command may return to this exact audition while the authored
/// revision is unchanged. An accepted one publishes its audio consequences.
pub(in crate::controller::dispatch) struct SuspendedAudio {
    trial: document::SuspendedTrial,
    playback: Box<crate::live_session::SuspendedPlayback>,
}

impl SuspendedAudio {
    pub(in crate::controller::dispatch) fn accept(self, outcome: &mut Outcome) {
        outcome.changed = true;
        outcome.samples_changed |= self.trial.samples_changed();
        if self.playback.had_voice() {
            outcome.audition.get_or_insert(AuditionCommand::Stop);
        }
    }

    pub(in crate::controller::dispatch) fn restore(
        self,
        owner: &mut Playback,
        assets: &mut AssetCatalogs,
    ) -> bool {
        if !self.trial.restore(&mut owner.doc, assets) {
            return false;
        }
        self.playback.restore(&mut owner.session);
        true
    }
}

#[must_use]
pub(in crate::controller::dispatch) enum HistoryChange {
    Empty,
    Document(assets::ProjectCatalogs),
    Song {
        previous: Box<Project>,
        restored: Option<workspace::Selection>,
        catalogs: Option<assets::ProjectCatalogs>,
    },
}

pub(in crate::controller::dispatch) enum AuditionStop {
    Preview,
    Layer,
    Solo(u64),
}

/// Authored changes and their audible publication share one transaction boundary.
pub struct Playback {
    doc: Document,
    session: LiveSession,
}

impl Playback {
    pub(in crate::controller) fn new(
        doc: Document,
        filter_grooves: Vec<cadence_core::filter_patterns::FilterEnvPreset>,
        auto_record: bool,
    ) -> Result<Self> {
        let mut live =
            cadence_core::live::Performance::new_with_flags(doc.project(), doc.flags().clone());
        let score =
            live.compile_with_grooves(doc.project(), doc.flags(), None, doc.filter_grooves_bank())?;
        Ok(Self {
            doc,
            session: LiveSession::new(live, score, filter_grooves, auto_record),
        })
    }

    pub(in crate::controller::dispatch) fn preview_patch(&self) -> RackPatch {
        self.session.preview_patch()
    }

    pub fn previewing(&self) -> bool {
        self.session.preview_audition().is_some()
    }

    pub(crate) fn preview_audition_rack(&self) -> Option<Id> {
        use preview::PreviewAuditionTarget::*;
        match &self.session.preview_audition()?.target {
            RackVoiceNote { rack_id, .. } | SampleSlice { rack_id, .. } => Some(*rack_id),
            BrowserSample { .. } | WorkflowPreset { .. } | RackNote { .. } => None,
        }
    }

    pub(crate) fn audition_badge(&self) -> Option<String> {
        self.session.audition_badge()
    }

    pub(crate) fn playback_toggle(&self) -> preview::PlaybackToggle {
        use preview::PlaybackToggle;
        if self.playing() {
            PlaybackToggle::Pause
        } else if self.session.preview_audition().is_some() {
            PlaybackToggle::StopPreview
        } else {
            PlaybackToggle::Play
        }
    }

    pub(in crate::controller::dispatch) fn preview_voice(
        &mut self,
        voice: preview::VoicePreview,
    ) -> Result<(Outcome, Option<String>, bool)> {
        let mut out = Outcome::default();
        if !voice.transient
            && self
                .session
                .preview_audition()
                .is_some_and(|active| active.target == voice.target)
        {
            self.session.clear_preview_audition();
            out.audition = Some(AuditionCommand::Stop);
            return Ok((out, None, false));
        }
        let stopped = if voice.transient {
            None
        } else {
            self.session.stop_score_audition(&self.doc)?
        };
        if let Some(audition) = stopped {
            if audition.solo {
                out.transport.push(TransportIntent::Play { playing: false });
                out.transport.push(TransportIntent::Seek {
                    step: self.transport().step,
                });
            }
            out.changed = true;
        }
        let label = format!("AUDITION · {}", voice.label);
        self.session.begin_preview_audition(voice.target, label);
        let banner = if voice.transient {
            String::new()
        } else {
            let verb = if matches!(voice.command, AuditionCommand::Sample(_)) {
                "Auditioning"
            } else {
                "Audition"
            };
            format!("{verb} {}", voice.label)
        };
        out.audition = Some(voice.command);
        Ok((out, Some(banner), stopped.is_some()))
    }

    pub(in crate::controller::dispatch) fn audition_node(
        &mut self,
        node: Id,
        rack: Id,
        length: Option<usize>,
        assets: &AssetCatalogs,
    ) -> Result<Audition> {
        let project = self.doc.project();
        ensure!(
            project.node_type(node)? == NodeType::Notes,
            "Rhythm/value sources need a note-producing derivation to audition"
        );
        let period = project.node_period(node)?;
        let length = length.unwrap_or(period.min(material::MAX_LITERAL_STEPS as u64) as usize);
        ensure!(
            (1..=material::MAX_LITERAL_STEPS).contains(&length),
            "Audition range must be 1..{} steps",
            material::MAX_LITERAL_STEPS
        );
        ensure!(
            rack == AUDITION_RACK_ID || project.voice_rack(rack).is_some(),
            "Audition instrument missing"
        );
        assets.rack_samples_ready(project, rack)?;
        let solo = !self.performance().playing || self.is_solo_auditioning();
        let anchor = if solo {
            0
        } else {
            self.performance()
                .boundary(project, project.timing.launch)?
        };
        let audition = Audition {
            node,
            rack,
            anchor,
            length,
            solo,
        };
        self.session.start_score_audition(&self.doc, audition)?;
        Ok(audition)
    }

    pub(in crate::controller::dispatch) fn mark_preview(
        &mut self,
        generation: Option<u32>,
    ) -> bool {
        if let Some(generation) = generation {
            self.session.note_audition_generation(generation);
            false
        } else {
            self.session.take_preview_audition().is_some()
        }
    }

    pub(in crate::controller::dispatch) fn audition_trial(
        &mut self,
        edit: Option<Edit>,
        rack: Option<Id>,
        assets: &mut AssetCatalogs,
        io: &dyn HostIo,
    ) -> Result<Outcome> {
        let has_edit = edit.is_some();
        let trial = self.doc.prepare_trial(edit)?;
        let project = trial.project(&self.doc);
        if let Some(id) = rack {
            project.voice_patch(id).context("Preview rack missing")?;
        }
        let previous = self
            .session
            .switch_preview_window(&self.doc, project, rack)?;
        let samples_changed = trial.publish(&mut self.doc, assets);
        if has_edit && samples_changed {
            assets.sync_score(self.doc.compiled(), io);
        }
        Ok(Outcome {
            changed: true,
            samples_changed,
            audition: previous.had_voice().then_some(AuditionCommand::Stop),
            ..Outcome::default()
        })
    }

    pub(in crate::controller::dispatch) fn suspend_preview(
        &mut self,
        rack: Option<Id>,
        assets: &mut AssetCatalogs,
    ) -> Result<SuspendedAudio> {
        let playback =
            self.session
                .switch_preview_window(&self.doc, self.doc.authored_project(), rack)?;
        let trial = self.doc.suspend_trial(assets);
        Ok(SuspendedAudio { trial, playback })
    }

    /// Publish one bank to both the document compiler and the sounding mixer.
    /// Replacing the table leaves the prepared transport window intact.
    pub(in crate::controller::dispatch) fn activate_grooves(
        &mut self,
        assets: &mut AssetCatalogs,
        bank: assets::PreparedGrooves,
    ) -> String {
        let message = bank.install(assets);
        self.publish_grooves(assets.current());
        message
    }

    pub(super) fn publish_grooves(&mut self, catalogs: &assets::ProjectCatalogs) {
        let bank = catalogs.compiled_bank();
        self.doc.set_filter_grooves_bank(Arc::clone(&bank));
        self.session
            .set_filter_grooves(bank, catalogs.grooves().to_vec());
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }
    pub fn performance(&self) -> &cadence_core::live::Performance {
        self.session.performance()
    }

    pub fn audio_score(&self) -> &ScoreWindow {
        self.session.audio_score()
    }

    pub fn transport(&self) -> &Transport {
        self.session.transport()
    }

    pub(in crate::controller::dispatch) fn arm_from_here(&mut self) {
        self.session.set_from_here(true)
    }

    pub fn is_from_here_armed(&self) -> bool {
        self.session.is_from_here_armed()
    }

    pub fn last_export(&self) -> Option<&ExportSummary> {
        self.session.last_export()
    }

    pub(in crate::controller::dispatch) fn record_export(
        &mut self,
        summary: ExportSummary,
    ) -> String {
        self.session.record_export(summary)
    }

    pub fn takes(&self) -> &TakeSession {
        self.session.takes()
    }

    pub fn is_solo_auditioning(&self) -> bool {
        self.performance().audition.is_some_and(|a| a.solo)
    }

    /// The song step a transport step maps to, or `None` past a continuing/stopping end.
    pub fn song_position_opt(&self, step: u64) -> Option<u64> {
        let length = self.doc.project().arrangement_steps().max(1) as u64;
        self.performance().timeline().song_step(step, length)
    }

    /// Authoritative observed transport step for views: live audio step while playing,
    /// or `transport.next_step` while paused so cueing/rewinding reflects immediately.
    pub fn observed_transport_step(&self, snapshot: &cadence_core::runtime::AudioSnapshot) -> u64 {
        if snapshot.playing {
            snapshot.absolute_step
        } else {
            self.performance().next_step
        }
    }

    /// Continuous sub-step song position for smooth 60/120fps playheads.
    /// Returns `None` during solo audition or past a continuing/stopping end.
    pub fn song_position_smooth(
        &self,
        snapshot: &cadence_core::runtime::AudioSnapshot,
    ) -> Option<f64> {
        if self.is_solo_auditioning() {
            return None;
        }
        let step = self.observed_transport_step(snapshot);
        let song_step = self.song_position_opt(step)?;
        let frac = if snapshot.playing {
            f64::from(snapshot.step_fraction.clamp(0.0, 0.9999))
        } else {
            0.0
        };
        Some(song_step as f64 + frac)
    }

    /// The song position a transport step stands for (clamped to the last step
    /// past a continuing/stopping end when a numeric coordinate is required).
    pub fn song_position(&self, step: u64) -> u64 {
        self.session.song_position(self.doc.project(), step)
    }

    pub fn song_step_heard(&self) -> u64 {
        self.song_position(self.transport().step)
    }

    /// Smooth song position in steps for projecting live automated curves and meters.
    ///
    /// While playing, uses [`Self::song_position_smooth`] so loop regions and live
    /// section jumps stay locked to heard audio; falls back to sub-step solo audition
    /// position or last heard step if `song_position_smooth` returns `None`.
    /// While stopped, projects at the current `arrange_step` cursor.
    pub(crate) fn live_query_time(
        &self,
        snapshot: &cadence_core::runtime::AudioSnapshot,
        editing_step: u32,
    ) -> f64 {
        if snapshot.playing {
            self.song_position_smooth(snapshot).unwrap_or_else(|| {
                if self.is_solo_auditioning() {
                    snapshot.absolute_step as f64
                        + f64::from(snapshot.step_fraction.clamp(0.0, 0.9999))
                } else {
                    self.song_step_heard() as f64
                }
            })
        } else {
            f64::from(editing_step)
        }
    }

    pub(in crate::controller::dispatch) fn finish_gesture(&mut self) {
        self.doc.break_coalesce();
    }

    pub(in crate::controller::dispatch) fn publish(
        &mut self,
        edit: document::SongEdit,
        workspace: &workspace::Workspace,
    ) -> Result<document::PublishedEdit> {
        let plan = edit.prepare(&self.doc, &self.session, workspace)?;
        plan.publish(&mut self.doc, &mut self.session, workspace.selection())
    }

    pub(in crate::controller::dispatch) fn sync_loaded_samples(
        &self,
        assets: &mut AssetCatalogs,
        io: &dyn HostIo,
    ) {
        assets.sync_score(self.doc.compiled(), io);
    }

    pub(in crate::controller::dispatch) fn required_sample_issues<'a>(
        &self,
        assets: &'a AssetCatalogs,
    ) -> Vec<&'a cadence_core::assets::SampleIssue> {
        assets.resolved().required_issues(self.doc.compiled())
    }

    pub(in crate::controller::dispatch) fn ready(&self, assets: &AssetCatalogs) -> bool {
        assets.ready(self.doc.compiled())
    }

    pub(in crate::controller::dispatch) fn ensure_samples_ready(
        &self,
        assets: &AssetCatalogs,
    ) -> Result<()> {
        assets.resolved().ensure_ready(self.doc.compiled())
    }

    pub(in crate::controller::dispatch) fn reload_sample_library(
        &self,
        assets: &mut AssetCatalogs,
        config: &cadence_core::config::UserConfig,
        io: &dyn HostIo,
    ) {
        assets.rediscover_samples(io, self.doc.save_path(), config);
        self.sync_loaded_samples(assets, io);
    }

    pub(in crate::controller::dispatch) fn voice_target(
        &self,
        workspace: &workspace::Workspace,
        rack: Option<Id>,
    ) -> Result<Id> {
        workspace.resolve_voice_rack_id(self.doc.authored_project(), rack)
    }

    pub(in crate::controller::dispatch) fn plan_load_preset(
        &self,
        rack: Id,
        spec: &str,
        assets: &AssetCatalogs,
        io: &dyn HostIo,
    ) -> Result<(document::SongEdit, bool)> {
        let preset = assets.resolve_rack_preset(io, spec)?;
        self.plan_install_preset(rack, preset)
    }

    pub(in crate::controller::dispatch) fn plan_install_preset(
        &self,
        rack: Id,
        preset: cadence_core::presets::RackPreset,
    ) -> Result<(document::SongEdit, bool)> {
        let has_samplers = preset.patch.has_samplers();
        let edit = self.doc.install_preset(rack, preset)?;
        Ok((edit, has_samplers))
    }

    pub(in crate::controller::dispatch) fn plan_add_zone(
        &self,
        workspace: &workspace::Workspace,
        rack: Option<Id>,
        change: ZoneAddition,
        assets: &mut AssetCatalogs,
        io: &dyn HostIo,
    ) -> Result<document::SongEdit> {
        let id = self.voice_target(workspace, rack)?;
        self.doc.plan_zone_addition(id, change, assets, io)
    }

    pub(in crate::controller::dispatch) fn plan_edit_zone(
        &self,
        editor: &Editor,
        rack: Option<Id>,
        zone: Option<u16>,
        change: ZoneEdit,
        assets: &mut AssetCatalogs,
        io: &dyn HostIo,
    ) -> Result<document::SongEdit> {
        let workspace = editor.workspace();
        let id = self.voice_target(workspace, rack)?;
        let zone = zone
            .or_else(|| {
                workspace
                    .active_rack_zone(self.doc.authored_project(), id)
                    .map(|z| z.id())
            })
            .context("Active zone missing")?;
        self.doc
            .plan_zone_edit(id, zone, change, editor.input().drag(), assets, io)
    }

    pub(in crate::controller::dispatch) fn plan_create_rack(
        &self,
        name: String,
        role: RackRole,
        sound: Option<workflow::SoundChoice>,
        assets: &mut AssetCatalogs,
        io: &dyn HostIo,
    ) -> Result<document::SongEdit> {
        let voice = if role.is_voice() {
            let choice = sound.unwrap_or(workflow::SoundChoice::Template(RackTemplate::Synth));
            Some(assets.materialize_sound_choice(io, &choice, false)?)
        } else {
            None
        };
        self.doc.create_rack(name, role, voice)
    }

    pub(in crate::controller::dispatch) fn write_project(
        &mut self,
        write: document::ProjectWrite,
        assets: &mut AssetCatalogs,
        recording: &RecordingState,
        config: &cadence_core::config::UserConfig,
        io: &dyn HostIo,
    ) -> Result<bool> {
        let change = write.publish(&mut self.doc, assets, recording, io)?;
        if change.base {
            assets.relocate_catalogs(io, &self.doc, config);
            self.publish_grooves(assets.current());
        }
        let changed = change.base || change.samples;
        if changed {
            assets.sync_score(self.doc.compiled(), io);
        }
        Ok(changed)
    }

    pub(in crate::controller::dispatch) fn replace_document(
        &mut self,
        project: Project,
        flags: LiveFlags,
        catalogs: &assets::ProjectCatalogs,
        destination: DocumentPath,
        recording: &RecordingState,
        io: &dyn HostIo,
    ) -> Result<()> {
        recording.require_released()?;
        let identity = self.doc.next_identity()?;
        let prepared = Document::prepare_snapshot(&project, flags, catalogs.compiled_bank())?;
        let live = self
            .session
            .prepare_new_document(prepared.compiled_song(&project), prepared.flags())?;
        self.finish_active_take(io)?;
        let disk_identity = match &destination {
            DocumentPath::Opened(path) => io.file_identity(path).ok(),
            DocumentPath::Suggested(_) => None,
        };
        self.doc.adopt(
            project,
            prepared,
            identity,
            catalogs.base().to_owned(),
            destination,
            disk_identity,
        );
        self.session.reset_document_context(live);
        self.session
            .set_filter_grooves_presets(catalogs.grooves().to_vec());
        Ok(())
    }

    pub(in crate::controller::dispatch) fn recover(
        &mut self,
        project: Project,
        flags: LiveFlags,
        recording: &RecordingState,
    ) -> Result<Project> {
        recording.require_released()?;
        let snapshot = Document::prepare_snapshot(&project, flags, self.doc.filter_grooves_bank())?;
        let live = self
            .session
            .prepare_recovery(&self.doc, &project, snapshot.flags())?;
        let previous = self.doc.install_recovery(project, snapshot);
        self.session.publish_recovery(live);
        Ok(previous)
    }

    /// A step crossing the document boundary starts a new performance.
    /// Changing just the sample base keeps the current performance and playhead.
    pub(in crate::controller::dispatch) fn step_history(
        &mut self,
        step: HistoryStep,
        selection: workspace::Selection,
        search: assets::PresetSearch<'_>,
        recording: &RecordingState,
        config: &cadence_core::config::UserConfig,
        io: &dyn HostIo,
    ) -> Result<HistoryChange> {
        let Some(entry) = self.doc.peek_step(step) else {
            return Ok(HistoryChange::Empty);
        };
        let boundary = entry.identity() != self.doc.identity();
        let (destination, base) = entry.destination();
        let catalogs = if boundary || base != self.doc.asset_base() {
            recording.require_released()?;
            Some(search.discover(
                io,
                destination,
                base,
                config,
                entry.project().groove_bank.as_ref(),
            ))
        } else {
            None
        };
        let bank = catalogs.as_ref().map_or_else(
            || self.doc.filter_grooves_bank(),
            assets::ProjectCatalogs::compiled_bank,
        );
        let score = self.doc.prepare_history(entry, bank)?;
        let song = score.compiled_song(entry.project());
        if boundary {
            let catalogs = catalogs.context("Missing catalogs for the incoming project")?;
            let live = self.session.prepare_new_document(song, score.flags())?;
            self.finish_active_take(io)?;
            self.doc.apply_step(step, selection, score)?;
            self.session.reset_document_context(live);
            self.session
                .set_filter_grooves_presets(catalogs.grooves().to_vec());
            return Ok(HistoryChange::Document(catalogs));
        }
        let edits =
            cadence_core::take::diff_project_edits(self.doc.authored_project(), entry.project());
        let live =
            self.session
                .prepare_song(&self.doc, song, edits, None, "Undo/redo", Vec::new())?;
        let (previous, restored) = self.doc.apply_step(step, selection, score)?;
        self.session.publish(live);
        if let Some(ref cat) = catalogs {
            self.session
                .set_filter_grooves_presets(cat.grooves().to_vec());
        }
        self.session.end_growth();
        Ok(HistoryChange::Song {
            previous: Box::new(previous),
            restored,
            catalogs,
        })
    }

    pub(in crate::controller::dispatch) fn attach_journal_directory(
        &mut self,
        path: PathBuf,
    ) -> Result<()> {
        ensure!(
            !self.session.takes().is_recording(),
            "Stop the active take before changing the journal directory"
        );
        self.session.set_takes_dir(path);
        Ok(())
    }

    pub(in crate::controller::dispatch) fn publish_take(
        &mut self,
        destination: perform::TakeDestination,
        io: &dyn HostIo,
    ) -> Result<String> {
        let (target, events) = self.session.publish_take(io, &self.doc, destination)?;
        Ok(format!(
            "Saved take: {} → {}",
            crate::view::take_description(self.take_bar_count(), events),
            target.display()
        ))
    }

    pub(in crate::controller::dispatch) fn change_take(
        &mut self,
        request: perform::TakeRequest,
        io: &dyn HostIo,
    ) -> Result<perform::TakeChange> {
        use crate::confirmation::TakeDisposition;
        use crate::live_session::PendingTake;
        use perform::{TakeChange, TakeRequest};
        let (pending, disposition) = match request {
            TakeRequest::Approved(approval, disposition) => {
                approval.plan().check(self.takes())?;
                return self.replace_take(approval.plan(), disposition, io);
            }
            TakeRequest::Load(path) => (
                PendingTake::load(self.takes(), path),
                TakeDisposition::Discard,
            ),
            TakeRequest::Discard => (PendingTake::discard(self.takes()), TakeDisposition::Discard),
        };
        if self.takes().needs_confirmation() {
            return Ok(TakeChange::Confirm(pending));
        }
        self.replace_take(&pending, disposition, io)
    }

    fn replace_take(
        &mut self,
        pending: &crate::live_session::PendingTake,
        disposition: crate::confirmation::TakeDisposition,
        io: &dyn HostIo,
    ) -> Result<perform::TakeChange> {
        use perform::{TakeChange, TakeDestination};
        let Some(path) = pending.load_path() else {
            let message = if self.session.discard_take(io) {
                self.takes().cleanup_warning().unwrap_or("Discarded take")
            } else {
                "No take to discard"
            };
            return Ok(TakeChange::Discarded(message.to_owned()));
        };
        let local = self.doc.asset_base().join(path);
        let resolved = if path.is_relative() && !io.is_file(path) && io.is_file(&local) {
            local
        } else {
            path.to_owned()
        };
        // Review first so an invalid file cannot seal a rolling take.
        let take = io.load_take(&resolved, true)?;
        let bars = take.review()?.bars().len();
        let events = take.events.len();
        self.finish_active_take(io)?;
        if matches!(disposition, crate::confirmation::TakeDisposition::Save) {
            self.publish_take(
                TakeDestination::Proposed(TakeDestination::suggested_path(&self.doc, io)?),
                io,
            )?;
        }
        let label = format!(
            "Loaded take · {} ← {} · mark a range to keep",
            crate::view::take_description(bars, events),
            resolved.display()
        );
        self.session.load_take(take, resolved);
        Ok(TakeChange::Loaded(label))
    }

    pub(in crate::controller::dispatch) fn arm_take(
        &mut self,
        intent: SwitchIntent,
        io: &dyn HostIo,
    ) -> Result<String> {
        let armed = intent.resolve(|| self.takes().is_armed());
        let recording = self.takes().is_recording();
        self.session.arm_take(armed, io)?;
        let message = if armed {
            if self.takes().is_recording() {
                "Take recording started · disarm to finish"
            } else {
                "Take armed · start playback to record"
            }
        } else if recording {
            self.takes()
                .cleanup_warning()
                .unwrap_or("Take disarmed & sealed · open Take to review")
        } else {
            "Take disarmed"
        };
        Ok(message.to_owned())
    }
    pub(in crate::controller::dispatch) fn take_cursor(
        &mut self,
        gesture: TakeGesture,
    ) -> Option<String> {
        self.session.navigate_take(gesture, self.take_bar_count())
    }

    /// `Lane ▶ Node` for a lane node launch.
    pub fn lane_launch_label(&self, lane: Id, node: Id) -> String {
        self.session
            .launch_label(self.document().project(), lane, node)
    }

    pub(in crate::controller::dispatch) fn finish_take_for_exit(
        &mut self,
        recording: &RecordingState,
        io: &dyn HostIo,
    ) -> Result<()> {
        recording.require_released()?;
        self.finish_active_take(io)?;
        self.takes().require_saved_recovery()
    }

    /// A failed score recompile leaves the off-timeline voice untouched.
    pub(in crate::controller::dispatch) fn stop_audition(
        &mut self,
    ) -> Result<Option<AuditionStop>> {
        let score = self.session.stop_score_audition(&self.doc)?;
        let preview = self.session.take_preview_audition();
        Ok(match score {
            Some(aud) if aud.solo => Some(AuditionStop::Solo(self.transport().step)),
            Some(_) => Some(AuditionStop::Layer),
            None => preview.map(|_| AuditionStop::Preview),
        })
    }

    pub(in crate::controller::dispatch) fn stop_preview(&mut self) {
        self.session.clear_preview_audition();
    }

    pub(in crate::controller::dispatch) fn switch_lane(
        &mut self,
        lane: Id,
        flag: MixFlag,
        intent: SwitchIntent,
    ) -> Result<LiveUpdate> {
        self.session.lane_switch(&mut self.doc, lane, flag, intent)
    }

    pub(in crate::controller::dispatch) fn clear_every_lane_flag(
        &mut self,
        flag: MixFlag,
    ) -> Result<LiveUpdate> {
        self.session.clear_lane_flag(&mut self.doc, flag)
    }

    pub(in crate::controller::dispatch) fn switch_rack(
        &mut self,
        rack: RackRef,
        flag: MixFlag,
        intent: SwitchIntent,
    ) -> Result<LiveUpdate> {
        self.session.rack_switch(&mut self.doc, rack, flag, intent)
    }

    pub(in crate::controller::dispatch) fn gate(
        &mut self,
        lane: Id,
        entry: Option<Launchable>,
        at: Option<Boundary>,
    ) -> Result<LiveUpdate> {
        self.session.gate(&mut self.doc, lane, entry, at)
    }

    pub(in crate::controller::dispatch) fn release_all(
        &mut self,
        at: Option<Boundary>,
    ) -> Result<LiveUpdate> {
        self.session.release_all(&mut self.doc, at)
    }

    pub(in crate::controller::dispatch) fn toggle_lane(
        &mut self,
        lane: Id,
        at: Option<Boundary>,
    ) -> Result<LiveUpdate> {
        self.session.toggle_lane(&mut self.doc, lane, at)
    }

    pub(in crate::controller::dispatch) fn perform_rides(
        &mut self,
        rides: Vec<crate::live_session::Ride>,
    ) -> Result<Outcome> {
        let changed = self.session.apply_rides(&self.doc, rides)?;
        Ok(Outcome {
            changed,
            ..Outcome::default()
        })
    }

    pub fn stage(&self) -> &Staging {
        self.session.stage()
    }

    pub fn staged_landing(&self, cursor: u32) -> Option<crate::live_session::StagedLanding<'_>> {
        self.session.staged_landing(self.doc.project(), cursor)
    }

    pub(in crate::controller::dispatch) fn start_stage(&mut self) -> Result<&'static str> {
        self.session.start_staging()?;
        Ok("Staging · launches, releases, mutes, solos and section changes will land together")
    }

    pub(in crate::controller::dispatch) fn review_stage(
        &mut self,
    ) -> Result<crate::live_session::Review> {
        self.session.review_staging()
    }

    pub(in crate::controller::dispatch) fn fire_from_jam(
        &mut self,
        cursor: u32,
    ) -> Result<Option<LiveUpdate>> {
        self.session.fire_from_jam(&mut self.doc, cursor)
    }

    pub(in crate::controller::dispatch) fn finish_stage(
        &mut self,
        choice: StageChoice,
        cursor: u32,
    ) -> Result<LiveUpdate> {
        self.session.finish_staging(&mut self.doc, choice, cursor)
    }

    /// Back falls through to navigation only when there was no live change to cancel.
    pub(in crate::controller::dispatch) fn try_cancel_pending(
        &mut self,
        all: bool,
    ) -> Result<Option<LiveUpdate>> {
        Ok(self
            .session
            .cancel_pending(&mut self.doc, all)?
            .map(|labels| LiveUpdate::Scheduled {
                label: format!("Cancelled {}", perform::summarize_change_labels(&labels)),
                id: None,
            }))
    }

    pub(in crate::controller::dispatch) fn cancel_pending(
        &mut self,
        all: bool,
    ) -> Result<LiveUpdate> {
        Ok(self.try_cancel_pending(all)?.unwrap_or_else(|| {
            LiveUpdate::Notice(if self.performance().pending().is_empty() {
                "Nothing pending".to_owned()
            } else {
                "Pending song edits stay · use Undo to remove them".to_owned()
            })
        }))
    }

    pub(in crate::controller::dispatch) fn unstage(&mut self) -> Option<String> {
        let (change, remaining) = self.session.pop_staged()?;
        let label = change.label(self.doc.project());
        Some(format!("Unstaged {label} · {remaining} staged"))
    }

    pub(in crate::controller::dispatch) fn refresh_audio(&mut self) -> Result<()> {
        self.session.refresh_audio(&self.doc)
    }

    pub(in crate::controller::dispatch) fn finish_active_take(
        &mut self,
        io: &dyn HostIo,
    ) -> Result<()> {
        self.session.finish_take(io)
    }

    /// The next performance is compiled before either the authored revision
    /// or the audible song advances. A failed extension leaves both intact.
    pub(in crate::controller::dispatch) fn extend_passage(
        &mut self,
        extension: overrides::KeepExtension,
    ) -> Result<Outcome> {
        let (edit, edits, next) = self.doc.prepare_extension(extension)?;
        let live = self
            .session
            .prepare_growth(&self.doc, edit.project(), edits)?;
        edit.install(&mut self.doc);
        self.session.publish(live);
        self.session.begin_growth(next);
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    pub(in crate::controller::dispatch) fn play(
        &mut self,
        playing: bool,
        io: &dyn HostIo,
    ) -> Result<(Outcome, Option<String>)> {
        let mut out = Outcome::default();
        let mut message = None;
        if playing && !self.is_solo_auditioning() {
            let now = self.transport_next();
            if self.stop_step().is_some_and(|stop| now >= stop) {
                let segment = Segment::new(now, 0, None, self.end_rule());
                self.session
                    .cue_for_playback(&self.doc, segment, "restart", io)?;
                out.changed = true;
                out.transport.push(TransportIntent::Seek { step: now });
            } else {
                let landed = self.session.open_take(io)?;
                message = self.landing_message(&landed);
            }
        }
        self.session.set_playing(playing);
        out.transport.push(TransportIntent::Play { playing });
        Ok((out, message))
    }

    pub(in crate::controller::dispatch) fn stop(
        &mut self,
        io: &dyn HostIo,
    ) -> Result<(Outcome, String)> {
        let (step, message) = if let Some(segment) = self.loop_stop() {
            let step = segment.from;
            let bar = self.doc.project().bar_map().bar_at_step(segment.song).bar + 1;
            self.session
                .replace_timeline(&self.doc, segment, "loop start")?;
            self.session.set_clock(step, step, false);
            (
                step,
                format!("Paused at loop start (bar {bar}) · stop again to return to song start"),
            )
        } else {
            let warning = self.session.rewind_song(&mut self.doc, io)?;
            let message = match warning {
                None => self
                    .takes()
                    .cleanup_warning()
                    .unwrap_or("Stopped · song start")
                    .to_owned(),
                Some(error) => format!("Stopped · {error:#}"),
            };
            (0, message)
        };
        Ok((
            Outcome {
                changed: true,
                transport: vec![
                    TransportIntent::Play { playing: false },
                    TransportIntent::Seek { step },
                ],
                ..Outcome::default()
            },
            message,
        ))
    }

    pub(in crate::controller::dispatch) fn restart_loop(
        &mut self,
    ) -> Result<(Outcome, &'static str)> {
        let (step, message) = if self.is_solo_auditioning() {
            self.session.seek(0);
            self.refresh_audio()?;
            (0, "Restarted audition · play/pause preserved")
        } else {
            let segment = self.restart_segment();
            let step = segment.from;
            self.session
                .replace_timeline(&self.doc, segment, "restart")?;
            self.session.seek(step);
            (step, "Restarted active loop · play/pause preserved")
        };
        Ok((
            Outcome {
                changed: true,
                transport: vec![TransportIntent::Seek { step }],
                ..Outcome::default()
            },
            message,
        ))
    }

    pub(in crate::controller::dispatch) fn cue(
        &mut self,
        step: usize,
        play: bool,
        region: Option<(u64, u64)>,
        io: &dyn HostIo,
    ) -> Result<(Outcome, String)> {
        let playing = play || self.playing();
        let now = self.transport_next();
        let segment = Segment::new(now, step as u64, region, self.end_rule());
        if playing {
            self.session
                .cue_for_playback(&self.doc, segment, "cue", io)?;
        } else {
            self.session.replace_timeline(&self.doc, segment, "cue")?;
        }
        self.session.set_clock(now, now, playing);
        let pos = self.doc.project().bar_map().format_pos(step as u64);
        Ok((
            Outcome {
                changed: true,
                transport: vec![
                    TransportIntent::Seek { step: now },
                    TransportIntent::Play { playing },
                ],
                ..Outcome::default()
            },
            format!("Cued {pos} · Score cursor unchanged"),
        ))
    }

    pub(in crate::controller::dispatch) fn schedule_bar(
        &mut self,
        bar: usize,
        step: u64,
    ) -> Result<LiveUpdate> {
        let at = self
            .doc
            .project()
            .bar_map()
            .snap_bar_up(self.transport_next());
        let segment = Segment::new(at, step, None, self.end_rule());
        let label = format!("Cue bar {}", bar + 1);
        let id = self
            .session
            .schedule_jump(&mut self.doc, segment, label.clone())?;
        Ok(LiveUpdate::Scheduled { label, id })
    }
    pub(in crate::controller::dispatch) fn change_loop(
        &mut self,
        change: transport::LoopChange,
        cursor: u32,
    ) -> Result<LiveUpdate> {
        use transport::LoopPlan;
        match self.loop_plan(change, cursor)? {
            LoopPlan::Song { clear } => {
                let active = self.playing_loop().is_some()
                    || self
                        .performance()
                        .pending_timeline()
                        .is_some_and(|(_, seg)| seg.region.is_some());
                if !clear || active {
                    let now = self.transport_next();
                    let segment = Segment::new(now, self.song_position(now), None, self.end_rule());
                    self.session.replace_timeline(&self.doc, segment, "song")?;
                }
                if clear {
                    self.session.remember_loop(None);
                    if !active {
                        return Ok(LiveUpdate::Notice("Cleared loop points".into()));
                    }
                }
                let label = if clear {
                    "Cleared loop points"
                } else {
                    "Playing the song"
                };
                Ok(LiveUpdate::Scheduled {
                    label: label.into(),
                    id: None,
                })
            }
            LoopPlan::Region {
                segment,
                region,
                label,
                scheduled,
            } => {
                let id = if scheduled {
                    self.session
                        .schedule_jump(&mut self.doc, segment, label.clone())?
                } else {
                    self.session.replace_timeline(&self.doc, segment, "loop")?;
                    None
                };
                self.session.remember_loop(Some(region));
                Ok(LiveUpdate::Scheduled { label, id })
            }
        }
    }

    pub(in crate::controller::dispatch) fn request_section(
        &mut self,
        section: Id,
        cursor: u32,
    ) -> Result<crate::live_session::SectionRequest> {
        self.session
            .request_section(self.doc.project(), section, cursor)
    }

    pub(in crate::controller::dispatch) fn jump_to(
        &mut self,
        target: &sections::PlacedSection,
        boundary: Option<Boundary>,
    ) -> Result<sections::Jump> {
        let plan = self.plan_jump(target, boundary)?;
        let label = format!("section {}", target.name);
        match plan {
            sections::Jump::Immediate(segment) => {
                self.session.replace_timeline(&self.doc, segment, &label)?;
                self.session.seek(segment.from);
            }
            sections::Jump::Queued { segment, .. } => {
                self.session.schedule_jump(&mut self.doc, segment, label)?;
            }
        }
        if plan.looping() {
            self.session.remember_loop(Some(target.region()));
        }
        Ok(plan)
    }

    pub(crate) fn next_instance_of(&self, id: Id, cursor: u32) -> Option<sections::PlacedSection> {
        self.session
            .next_instance_of(self.doc.project(), id, cursor)
    }

    pub(in crate::controller::dispatch) fn observe_transport(
        &mut self,
        clock: Observation,
        io: &dyn HostIo,
    ) -> Result<(Option<String>, Option<overrides::KeepExtension>)> {
        let was_playing = self.performance().playing;
        self.session
            .set_clock(clock.step, clock.next, clock.playing);
        let landed = self.session.land_due();
        self.session.advance_take(clock.next);
        let message = self.landing_message(&landed);
        let extension = if clock.playing {
            self.session.plan_growth(&self.doc)?
        } else {
            if was_playing && !self.is_solo_auditioning() {
                let length = self.doc.project().arrangement_steps() as u64;
                if self
                    .performance()
                    .timeline()
                    .stop_at(clock.next, length)
                    .is_some_and(|stop| clock.next >= stop)
                {
                    self.session.end_growth();
                    self.finish_active_take(io)
                        .context("Take could not be finalized")?;
                }
            }
            None
        };
        Ok((message, extension))
    }

    pub(in crate::controller::dispatch) fn audition_ended(
        &mut self,
        snapshot: &cadence_core::runtime::AudioSnapshot,
    ) -> bool {
        self.session.observe_audition_snapshot(snapshot)
    }

    pub(in crate::controller) fn pause_transport(&mut self) {
        self.session.set_playing(false);
    }

    pub fn is_any_auditioning(&self) -> bool {
        self.session.has_any_audition()
    }

    pub fn follow_mode(&self) -> cadence_core::follow::FollowMode {
        self.follow().mode()
    }

    pub(crate) fn follow(&self) -> &FollowState {
        self.session.follow()
    }

    pub(crate) fn live_projection(&self, observed_step: u64) -> LiveProjection<'_> {
        self.session.projection(observed_step)
    }

    pub(in crate::controller::dispatch) fn change_follow(
        &mut self,
        intent: SwitchIntent,
    ) -> FollowMode {
        match intent {
            SwitchIntent::Set(enabled) => self.session.enable_follow(enabled),
            SwitchIntent::Toggle => self.session.toggle_follow(),
        }
        self.follow().mode()
    }

    pub(in crate::controller::dispatch) fn observe_material(
        &mut self,
        step: u64,
        request: PlaybackRequest,
    ) {
        self.session.observe_follow(&self.doc, step, request);
    }

    pub(in crate::controller) fn follow_position(&self) -> Option<u32> {
        if !self.session.follow().active() || self.is_solo_auditioning() {
            return None;
        }
        self.song_position_opt(self.transport().step)
            .and_then(|step| step.try_into().ok())
    }

    pub(in crate::controller) fn suspend_follow(&mut self) {
        self.session.suspend_follow();
    }

    pub(in crate::controller) fn apply_device_preferences(
        &mut self,
        armed: bool,
        follow: bool,
        io: &dyn HostIo,
    ) -> Result<()> {
        self.session.arm_take(armed, io)?;
        self.session.enable_follow(follow);
        Ok(())
    }
}
