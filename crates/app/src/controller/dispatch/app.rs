//! Composition root. Only this module owns the complete session.
use super::parameters::{Change, ParamPlan};
use super::session::IncomingSong;
use super::zones::{ZoneAddition, ZoneEdit};
use super::EditDecision;
use super::{
    self as dispatch,
    playback::{self, Playback},
    ExplicitTake,
};
use crate::browser::BrowserTarget;
use crate::controller::dispatch::playback::assets::{SampleIntent, SampleRequest};
use crate::controller::{editor::Editor, hardware::Hardware};
use crate::live_session::LiveUpdate;
use crate::perform::TakeDestination;
use crate::workspace::{PlacementVisit, Visit};
use crate::*;
use cadence_core::config::UserConfig;

struct SuspendedPreview {
    browser: crate::controller::editor::SuspendedView,
    audio: playback::SuspendedAudio,
    feedback: feedback::Feedback,
}

/// Coordinates the independent song, editor and device lifetimes.
pub struct App {
    playback: Playback,
    editor: Editor,
    hardware: Hardware,
    io: Arc<dyn HostIo>,
    assets: AssetCatalogs,
    feedback: feedback::Feedback,
}

impl App {
    /// Construct a pure in-memory session backed by [`MemoryHostIo`] with zero OS filesystem reads.
    pub fn new_in_memory(project: Project, save_path: PathBuf) -> Result<Self> {
        Self::new_in_memory_with_flags(project, LiveFlags::default(), save_path)
    }

    /// Construct a pure in-memory session with explicit [`LiveFlags`] and zero OS filesystem reads.
    pub fn new_in_memory_with_flags(
        project: Project,
        flags: LiveFlags,
        save_path: PathBuf,
    ) -> Result<Self> {
        let root = save_path
            .parent()
            .filter(|p| p.is_absolute() && !p.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/virtual"));
        let io = Arc::new(crate::host_io::MemoryHostIo::new(root));
        let project_dir = absolute_parent_with_io(io.as_ref(), &save_path)?;
        let library = SampleLibrary::empty_virtual(project_dir);
        Self::with_host_io(project, flags, DocumentPath::Opened(save_path), library, io)
    }

    /// Construct a pure session backed by an injected [`HostIo`] and empty sample roots
    /// (zero OS filesystem reads when paired with [`MemoryHostIo`]).
    pub fn new_with_host_io(
        project: Project,
        save_path: PathBuf,
        io: Arc<dyn HostIo>,
    ) -> Result<Self> {
        let project_dir = absolute_parent_with_io(io.as_ref(), &save_path)?;
        let library = SampleLibrary::empty_virtual(project_dir);
        Self::with_host_io(
            project,
            LiveFlags::default(),
            DocumentPath::Suggested(save_path),
            library,
            io,
        )
    }

    /// Full constructor injecting [`HostIo`] alongside explicit `LiveFlags` and `SampleLibrary`.
    pub fn with_host_io(
        project: Project,
        flags: LiveFlags,
        destination: DocumentPath,
        library: SampleLibrary,
        io: Arc<dyn HostIo>,
    ) -> Result<Self> {
        let asset_base = match library.project_directory() {
            Some(dir) => PathBuf::from(dir),
            None => io.current_dir()?,
        };
        let preferences = preferences::Preferences::default();
        let catalogs = playback::assets::PresetSearch::Directories(&[]).discover(
            io.as_ref(),
            destination.path(),
            &asset_base,
            preferences.get(),
            project.groove_bank.as_ref(),
        );
        let assets = AssetCatalogs::new(
            library,
            catalogs,
            Vec::new(),
            SampleRoots::Configured(Vec::new()),
        );
        Self::with_assets(project, flags, destination, assets, io, preferences)
    }

    pub(super) fn with_assets(
        project: Project,
        flags: LiveFlags,
        destination: DocumentPath,
        assets: AssetCatalogs,
        io: Arc<dyn HostIo>,
        preferences: preferences::Preferences,
    ) -> Result<Self> {
        let asset_base = assets.current().base().to_owned();
        let groove_bank = assets.current().compiled_bank();
        let groove_presets = assets.current().grooves().to_vec();
        let disk_identity = match &destination {
            DocumentPath::Opened(path) => io.file_identity(path).ok(),
            DocumentPath::Suggested(_) => None,
        };
        let doc = Document::new(
            project,
            flags,
            destination,
            disk_identity,
            asset_base,
            Arc::clone(&groove_bank),
        )?;
        let playback = Playback::new(doc, groove_presets, preferences.get().auto_record_takes)?;
        let editor = Editor::new(playback.document());
        let mut app = Self {
            playback,
            editor,
            hardware: Hardware::new(preferences),
            io,
            assets,
            feedback: Default::default(),
        };
        app.sync_loaded_samples();
        app.surface_groove_warnings();
        Ok(app)
    }

    /// Only the clock acknowledged by the engine advances a performance.
    /// Device and audition observations remain meaningful during a seek.
    pub fn observe_snapshot(&mut self, snapshot: &cadence_core::runtime::AudioSnapshot) -> Outcome {
        let outcome = if snapshot.pending {
            Outcome::default()
        } else {
            self.observe_clock(playback::Observation {
                step: snapshot.absolute_step,
                next: snapshot.next_step,
                playing: snapshot.playing,
            })
        };
        if self.playback.audition_ended(snapshot) {
            self.feedback.finish_preview();
        }
        if let Some(message) = self
            .hardware
            .observe_audio(&snapshot.health, snapshot.input)
        {
            self.feedback.show(message);
        }
        outcome
    }

    fn observe_clock(&mut self, clock: playback::Observation) -> Outcome {
        let mut outcome = Outcome::default();
        match self.playback.observe_transport(clock, self.io.as_ref()) {
            Ok((message, extension)) => {
                if let Some(message) = message {
                    self.feedback.show(message);
                }
                if let Some(extension) = extension {
                    match self.playback.extend_passage(extension) {
                        Ok(growth) => outcome.merge(growth),
                        Err(error) => self
                            .feedback
                            .show(format!("Could not extend kept passage · {error:#}")),
                    }
                }
            }
            Err(error) => self.feedback.show(format!("{error:#}")),
        }
        if self.playback.performance().needs_extension() {
            match self.playback.refresh_audio() {
                Ok(()) => outcome.changed = true,
                Err(error) => self.feedback.show(format!("Live: {error:#}")),
            }
        }
        self.sync_viewports();
        if self.playback.follow().active() {
            let step = clock.step;
            if let Some(request) = self.editor.workspace().follow_request(
                self.playback.document().project(),
                self.playback.playback_clock(step),
            ) {
                self.playback.observe_material(step, request);
            }
        }

        outcome
    }

    fn advance(&mut self, steps: u64) -> Outcome {
        let Some(clock) = self.playback.advance(steps) else {
            return Outcome::default();
        };
        let mut out = self.observe_clock(clock);
        let bar_start = self
            .document()
            .project()
            .bar_map()
            .snap_bar_down(clock.next.saturating_sub(1));
        if self.playback.performance().base != bar_start {
            match self.playback.refresh_audio() {
                Ok(()) => out.changed = true,
                Err(error) => self.set_status(format!("Live window update failed · {error:#}")),
            }
        }
        out
    }

    fn play(&mut self, playing: bool) -> Result<Outcome> {
        let (mut out, message) = self.playback.play(playing, self.io.as_ref())?;
        if let Some(message) = message {
            self.feedback.show(message);
        }
        if !playing {
            self.hardware.transport_stopped(&mut out);
        }
        Ok(out)
    }

    fn stop(&mut self) -> Result<Outcome> {
        let mut out = self.stop_audition()?;
        let (stopped, message) = self.playback.stop(self.io.as_ref())?;
        out.merge(stopped);
        self.hardware.transport_stopped(&mut out);
        self.editor.dismiss_transport_menu();
        self.assets.cancel_sample_audition();
        out.audition = Some(AuditionCommand::Stop);
        self.feedback.show(message);
        Ok(out)
    }

    fn cue(&mut self, step: usize, play: bool, region: Option<(u64, u64)>) -> Result<Outcome> {
        let (out, message) = self.cue_step(step, play, region)?;
        self.feedback.show(message);
        Ok(out)
    }

    fn cue_step(
        &mut self,
        step: usize,
        play: bool,
        region: Option<(u64, u64)>,
    ) -> Result<(Outcome, String)> {
        ensure!(
            step < self.document().project().arrangement_steps(),
            "Song step out of range"
        );
        let mut out = if self.playback.is_solo_auditioning() {
            self.stop_audition()?
        } else {
            Outcome::default()
        };
        let (cue, message) = self.playback.cue(step, play, region, self.io.as_ref())?;
        out.merge(self.hardware.release_held());
        out.merge(cue);
        Ok((out, message))
    }

    fn cue_bar(&mut self, bar: usize) -> Result<Outcome> {
        let project = self.document().project();
        ensure!(bar < project.bars.get(), "Bar out of range");
        let step = project.bar_map().bar_start(bar);
        if self.playback.playing() && !self.playback.is_solo_auditioning() {
            let update = self.playback.schedule_bar(bar, step)?;
            Ok(self.report_live(update))
        } else {
            self.cue(step as usize, false, None)
        }
    }

    fn restart_loop(&mut self) -> Result<Outcome> {
        let (mut out, message) = self.playback.restart_loop()?;
        out.merge(self.hardware.release_held());
        self.set_status(message);
        Ok(out)
    }

    fn jump_section(&mut self, section: Id, at: Option<Boundary>) -> Result<Outcome> {
        use crate::live_session::SectionRequest;
        let cursor = self.editor.workspace().arrange().step;
        let target = match self.playback.request_section(section, cursor)? {
            SectionRequest::Staged(update) => return Ok(self.report_live(update)),
            SectionRequest::Jump(target) => target,
        };
        let mut out = if self.playback.is_solo_auditioning() {
            self.stop_audition()?
        } else {
            Outcome::default()
        };
        match self.playback.jump_to(&target, at)? {
            sections::Jump::Immediate(segment) => {
                self.move_cursor(Cursor::Score(None, target.start_step));
                self.set_status(target.name);
                out.transport
                    .push(TransportIntent::Seek { step: segment.from });
            }
            sections::Jump::Queued { segment, sooner } => {
                let bars = self.document().project().bar_map();
                let bar = bars
                    .bar_at_step(self.playback.song_position(segment.from))
                    .bar
                    + 1;
                let label = if let Some(sooner) = sooner {
                    let next = bars.bar_at_step(self.playback.song_position(sooner)).bar + 1;
                    let hint = self
                        .performance_bank()
                        .section_key(section)
                        .map_or_else(|| "repeat".to_owned(), |key| format!("{key} again"));
                    format!("{} at bar {bar} · {hint} for bar {next}", target.name)
                } else {
                    format!("{} at bar {bar}", target.name)
                };
                self.feedback.show(label);
            }
        }
        out.changed = true;
        Ok(out)
    }

    fn performance_bank(&self) -> commands::performance::PerformanceBank<'_> {
        commands::performance::PerformanceBank::new(self.document().project(), self.editor.input())
    }

    fn fields(&self) -> value_editor::Fields<'_> {
        value_editor::Fields::new(&self.playback, self.editor.workspace(), &self.assets)
    }

    fn submit_sheet(&mut self, submission: super::authoring::Submission) -> Result<Outcome> {
        use super::authoring::Plan;
        let plan = submission.prepare(
            self.playback.document(),
            &mut self.assets,
            self.io.as_ref(),
            self.editor.graph_focused(),
        )?;
        let mut outcome = match plan {
            Plan::Author(op) => self.execute_song_op(op)?,
            Plan::Session(op) => self.execute_session(op)?,
            Plan::Hardware(op) => self.execute_hardware(op)?,
            Plan::Save(save) => return self.save_asset(save),
            Plan::Write(edit) => self.publish(edit)?,
        };
        self.editor.sheet_outcome(None);
        self.end_audition_after_commit(&mut outcome);
        Ok(outcome)
    }

    fn submit_field(&mut self) -> Result<Outcome> {
        let state = self
            .editor
            .overlays()
            .value_input()
            .context("Value entry missing")?;
        let result = self
            .fields()
            .submit(state)
            .and_then(|sub| self.execute_value_submission(sub));
        self.editor.finish_value(&result);
        match result {
            Ok(outcome) => Ok(outcome),
            Err(error) => {
                self.feedback.show(format!("{error:#}"));
                Ok(Outcome::default())
            }
        }
    }

    fn selection_plan(&self) -> super::group::SelectionPlan<'_> {
        super::group::SelectionPlan::new(
            self.document(),
            self.editor.workspace(),
            self.editor.input().drag(),
        )
    }

    fn apply_clipboard(&mut self, operation: clipboard::ClipboardOp) -> Result<Outcome> {
        use clipboard::ClipboardOp;
        let plan = self.selection_plan();
        match operation {
            ClipboardOp::Paste { after } => self.apply_edit_decision(plan.paste(after)?),
            ClipboardOp::Cut => {
                let copied = plan.copy()?;
                let edit = plan.cut(&copied.clip)?;
                let result = self.apply_edit_decision(edit)?;
                if result.changed {
                    self.editor.accept_copy(copied.clip);
                }
                Ok(result)
            }
            ClipboardOp::Copy | ClipboardOp::CopySelection => {
                let copied = plan.copy()?;
                let announce = matches!(operation, ClipboardOp::Copy).then_some(copied.label);
                self.editor.accept_copy(copied.clip);
                if let Some(mut message) = announce {
                    if let Some(key) = self.commands().shortcut_hint(StudioCommand::Paste) {
                        message.push_str(&format!(" · {key} pastes"));
                    }
                    self.feedback.show(message);
                }
                Ok(Outcome::default())
            }
        }
    }

    fn apply_edit_decision(&mut self, plan: EditDecision) -> Result<Outcome> {
        match plan {
            EditDecision::Focus(focus, label) => {
                self.interrupt_follow();
                self.present_edit(
                    None,
                    workspace::EditResult {
                        binding: None,
                        focus: Some(focus),
                    },
                    label,
                );
                Ok(Outcome::default())
            }
            EditDecision::Unchanged => Ok(Outcome::default()),
            EditDecision::Write(edit) => self.publish(edit),
            EditDecision::WriteAndHear(edit, request) => {
                let mut outcome = self.publish(edit)?;
                if outcome.changed {
                    match self.audition(request) {
                        Ok(preview) => outcome.merge(preview),
                        Err(error) => self
                            .feedback
                            .append(&format!(" · audition unavailable · {error:#}")),
                    }
                }
                Ok(outcome)
            }
            EditDecision::WriteAndCue(edit, step) => {
                let mut outcome = self.publish(edit)?;
                match self.cue_step(step as usize, self.playback.playing(), None) {
                    Ok((cue, _)) => outcome.merge(cue),
                    Err(error) => self
                        .feedback
                        .append(&format!(" · could not cue · {error:#}")),
                }
                Ok(outcome)
            }
            EditDecision::Notice(label) => {
                self.feedback.show(label);
                Ok(Outcome::default())
            }
        }
    }

    fn change_loop(&mut self, change: transport::LoopChange) -> Result<Outcome> {
        let cursor = self.editor.workspace().arrange().step;
        let update = self.playback.change_loop(change, cursor)?;
        Ok(self.report_live(update))
    }

    pub fn observe_pointer(&mut self, observation: pointer::PointerObservation) {
        self.editor.observe_pointer(observation)
    }

    pub fn window_lost_focus(&mut self, key_pie: bool) -> Outcome {
        if self.editor.lose_focus(key_pie) {
            self.feedback.close_radial();
        }
        self.hardware.release_held()
    }

    pub fn has_pending_or_active_audition(&self) -> bool {
        self.playback.is_any_auditioning()
            || (self.editor.overlays().browser().is_some()
                && self.assets.pending_sample_action() == Some(SampleIntent::Audition))
    }

    pub fn needs_live_redraw(&self, snapshot: &cadence_core::runtime::AudioSnapshot) -> bool {
        snapshot.has_visual_activity()
            || self.has_pending_or_active_audition()
            || (snapshot.input.status == cadence_core::runtime::AudioInputStatus::Running
                && self.editor.devices_focused())
            || self.recording().is_active()
            || self.browser_busy()
    }

    pub fn audio_health_alert_changed(&self, health: &cadence_core::runtime::AudioHealth) -> bool {
        self.hardware.capture().health_changed(health)
    }

    pub fn pane_content(&self, tile: layout::TileId) -> Option<view::PaneContent> {
        use view::PaneContent;
        let w = self.editor.workspace();
        let project = self.document().project();
        let deck = w.layout().deck(tile)?;
        Some(match deck.kind {
            DeckKind::Bank => PaneContent::Bank {
                context: w.bank_viewport_context(project, tile)?,
                sections: self.performance_bank().section_items(&self.playback),
                jam: self.editor.is_jam(),
            },
            DeckKind::Mixer => PaneContent::Mixer {
                zoom: w.lens_at(DeckKind::Mixer, Some(tile))?.state.mixer.zoom(),
                strips: project.racks.len() + 1,
            },
            DeckKind::Macros => {
                let (zoom, bindings) = w.macro_viewport_context(project, tile)?;
                PaneContent::Macros { zoom, bindings }
            }
            _ => return None,
        })
    }

    pub fn observe_panes(
        &mut self,
        inspection: view::InspectionViewport,
        panes: impl IntoIterator<Item = (layout::TileId, view::PaneCapacity)>,
    ) {
        self.editor
            .measure(self.playback.document(), &self.assets, inspection, panes);
        self.sync_viewports();
    }

    pub fn record_export(&mut self, summary: ExportSummary) {
        self.feedback.show(self.playback.record_export(summary));
    }

    pub fn frame_view(
        &self,
        snapshot: &cadence_core::runtime::AudioSnapshot,
        audio_status: &str,
    ) -> view::FrameView {
        self.projection(snapshot).build(audio_status)
    }

    /// Capture read-only presentation data for one audio observation. Inspecting
    /// a single surface does not require painting every visible lens.
    pub fn projection<'a>(
        &'a self,
        snapshot: &'a cadence_core::runtime::AudioSnapshot,
    ) -> view::FrameProjection<'a> {
        let config_path = if self.editor.show_settings() {
            self.io.config_path().display().to_string()
        } else {
            String::new()
        };
        view::FrameProjection::new(
            &self.playback,
            &self.editor,
            &self.hardware,
            &self.assets,
            snapshot,
            &self.feedback,
            config_path,
        )
    }

    /// Pure read-only inspection of a node and its musical context.
    pub fn inspect_node(&self, node: Option<Id>) -> NodeInspection {
        NodeInspection::read(self.document(), self.editor.workspace(), node)
    }

    /// Pure read-only inspection of resolved sample assets for the current score.
    pub fn inspect_assets(&self) -> AssetsInspection {
        self.assets.inspect_assets(self.document().compiled())
    }

    /// Execute a workspace, viewport, selection, or navigation transition.
    /// Structurally cannot mutate the document, cancel a preview trial, or touch host I/O.
    pub fn view(&mut self, op: impl Into<ViewOp>) -> Result<Outcome> {
        let result = self.execute_view(op.into());
        self.sync_viewports();
        result
    }

    /// Execute a live performance, transport, loop, mix-flag, audition, or take-cursor transition.
    /// Preserves active browser preview trials and never acquires document-commit authority.
    pub fn live(&mut self, op: impl Into<LiveOp>) -> Result<Outcome> {
        let result = self.execute_live(op.into());
        self.sync_viewports();
        result
    }

    /// Execute an authored song mutation through the single transactional publication boundary.
    /// Suspends any active browser preview trial (restoring it on error) before committing.
    pub fn author(&mut self, op: impl Into<SongOp>) -> Result<Outcome> {
        let result = self.execute_authored(op.into());
        self.sync_viewports();
        result
    }

    /// Execute a hardware, MIDI, audio-input, or recording-capture operation.
    /// Preserves active browser preview trials and cannot mutate the document.
    pub fn hardware(&mut self, op: impl Into<HardwareOp>) -> Result<Outcome> {
        let result = self.execute_hardware(op.into());
        self.sync_viewports();
        result
    }

    /// Execute a session persistence, asset-catalog, export, bounce, dialog, or quit operation.
    /// Only this capability holds [`HostIo`], document-replacement, and quit authority.
    pub fn session(&mut self, op: impl Into<SessionOp>) -> Result<Outcome> {
        let result = self.execute_session(op.into());
        self.sync_viewports();
        result
    }

    /// Execute a material/pattern canvas pointer operation.
    pub fn pointer_material(&mut self, op: pointer::MaterialOp) -> Result<Outcome> {
        let result = self.execute_material_pointer(op);
        self.sync_viewports();
        result
    }

    /// Execute a score/arrangement/orbit pointer operation.
    pub fn pointer_score(&mut self, op: pointer::ScoreOp) -> Result<Outcome> {
        let result = self.execute_score_pointer(op);
        self.sync_viewports();
        result
    }

    /// Execute a mixer strip pointer operation.
    pub fn pointer_mixer(&mut self, op: pointer::MixerOp) -> Result<Outcome> {
        let result = self.execute_mixer_pointer(op);
        self.sync_viewports();
        result
    }

    /// Execute a Sound Rack chain pointer operation.
    pub fn pointer_chain(&mut self, op: pointer::ChainOp) -> Result<Outcome> {
        let result = self.execute_chain_pointer(op);
        self.sync_viewports();
        result
    }

    /// Execute an object-deck control pointer operation.
    pub fn pointer_control(&mut self, op: pointer::ControlOp) -> Result<Outcome> {
        let result = self.execute_control_pointer(op);
        self.sync_viewports();
        result
    }

    /// Execute a continuous pointer drag/scrub operation.
    pub fn pointer_drag(&mut self, op: pointer::DragOp) -> Result<Outcome> {
        let result = self.execute_drag_pointer(op);
        self.sync_viewports();
        result
    }

    /// Execute a source-addressed lens pointer operation (graph, sound rack, or sample deck).
    pub fn pointer_lens(&mut self, op: pointer::LensOp) -> Result<Outcome> {
        let result = self.execute_lens_pointer(op);
        self.sync_viewports();
        result
    }

    /// Execute a performance/bank/macro/take/devices pointer operation.
    pub fn pointer_performance(&mut self, op: pointer::PerformanceOp) -> Result<Outcome> {
        let result = self.execute_performance_pointer(op);
        self.sync_viewports();
        result
    }

    /// Execute a modal overlay, sheet, or radial ring pointer operation.
    pub fn pointer_overlay(&mut self, op: pointer::OverlayOp) -> Result<Outcome> {
        let result = self.execute_overlay_pointer(op);
        self.sync_viewports();
        result
    }

    /// Handle a decoded keyboard event.
    pub fn key(&mut self, key: impl Into<DecodedKey>) -> Result<Outcome> {
        let result = self.press(key.into());
        self.sync_viewports();
        result
    }

    /// Execute a named Studio command from the command catalog or palette.
    pub fn studio(&mut self, command: StudioCommand) -> Result<Outcome> {
        let result = self.execute_studio(command);
        self.sync_viewports();
        result
    }

    /// Execute an inline sample-browser action.
    pub fn browser(&mut self, action: BrowserAction) -> Result<Outcome> {
        let result = self
            .editor
            .browser_action(self.document(), action)
            .and_then(|outcome| self.execute_browser_action(outcome));
        self.sync_viewports();
        result
    }

    /// Open a contextual radial menu for `target`.
    pub fn open_menu(&mut self, target: RadialTarget, origin: RadialOrigin) -> Result<Outcome> {
        let result = self.open_radial(target, origin);
        self.sync_viewports();
        result
    }

    /// Begin a pointer drag gesture so subsequent parameter edits coalesce into one undo entry.
    pub fn begin_drag(&mut self) {
        self.playback.finish_gesture();
        self.editor.begin_drag(self.playback.document().revision());
    }

    /// End the active pointer drag gesture.
    pub fn end_drag(&mut self) {
        self.editor.end_drag();
        self.playback.finish_gesture();
    }

    /// Toggle mute or solo on a lane, rack, or rack zone using the target's true authority domain.
    pub fn toggle_mix(&mut self, target: MixTarget, flag: MixFlag) -> Result<Outcome> {
        let result = self.change_mix(target, flag, SwitchIntent::Toggle);
        self.sync_viewports();
        result
    }

    /// Toggle bypass on a transform stage, module, effect, or rack modulator.
    pub fn toggle_bypass(&mut self, target: BypassTarget) -> Result<Outcome> {
        let result = self.change_bypass(target, SwitchIntent::Toggle);
        self.sync_viewports();
        result
    }

    pub fn observe_midi_ports(
        &mut self,
        inputs: impl Into<cadence_core::runtime::MidiPortScan>,
        outputs: impl Into<cadence_core::runtime::MidiPortScan>,
    ) -> MidiConnectRequest {
        self.hardware.observe_midi_ports(inputs, outputs)
    }

    #[must_use = "Release all sounding notes from the previous MIDI input"]
    pub fn replace_midi_input(&mut self, port: MidiPort) -> Vec<RackNoteOff> {
        self.playback.finish_gesture();
        self.hardware.replace_midi_input(port)
    }

    pub fn set_midi_out_port(&mut self, port: MidiPort) {
        self.hardware.set_midi_out_port(port);
    }

    fn midi_input(&mut self, event: cadence_core::runtime::MidiInputEvent) -> Result<Outcome> {
        use midi::Incoming;
        let mut outcome = match self.hardware.receive_midi(self.io.as_ref(), event)? {
            Incoming::Lost(out) => {
                self.playback.finish_gesture();
                if let Some(warning) = self.midi().input_warning() {
                    self.feedback.show(warning.to_owned());
                }
                out
            }
            Incoming::Learned(update) => self.device_outcome(update),
            Incoming::Released(out) => out,
            Incoming::Message {
                message,
                source,
                value,
            } => {
                let mut result = Outcome::default();
                let mut label = String::new();
                for op in self.midi_surface().routes(message) {
                    let (out, text) = self.perform_midi(op)?;
                    if !text.is_empty() {
                        label = text;
                    }
                    result.merge(out);
                }
                if !label.is_empty() {
                    self.hardware.log_message(source, value, label)
                }
                result
            }
        };
        self.sync_midi_feedback(&mut outcome);
        Ok(outcome)
    }

    fn perform_midi(&mut self, op: midi::Operation) -> Result<(Outcome, String)> {
        use cadence_core::midi_map::MidiFeedback;
        use midi::{MidiTransportOp, Operation, Turn};
        let (mut out, line1, line2) = match op {
            Operation::Unmapped => return Ok((Outcome::default(), "unmapped".into())),
            Operation::Launch { lane, entry } => {
                let name = self.playback.lane_launch_label(lane, entry.node);
                let out = self.execute_live(LiveOp::Launch {
                    lane,
                    entry,
                    at: None,
                })?;
                (out, "Launch Slot".into(), name)
            }
            Operation::Transport { op, label } => {
                let out = match op {
                    MidiTransportOp::Play => self.execute_live(LiveOp::Play { playing: true })?,
                    MidiTransportOp::PlayPause => self.play_or_stop_preview()?,
                    MidiTransportOp::Stop => self.execute_live(LiveOp::Stop)?,
                    MidiTransportOp::ToggleRecord => self.toggle_midi_record()?,
                    MidiTransportOp::ClearLoop => {
                        self.execute_live(LiveOp::Loop(LoopChange::Clear))?
                    }
                    MidiTransportOp::LoopSection => self
                        .execute_studio(StudioCommand::Transport(TransportCommand::LoopSection))?,
                    MidiTransportOp::KeepAllOverrides => {
                        self.execute_authored(ParamOp::KeepOverride { lane: None }.into())?
                    }
                };
                (out, label.into(), self.status().to_owned())
            }
            Operation::Switch { lane, flag, intent } => {
                let out = self.execute_live(LiveOp::Mix {
                    target: LiveMixTarget::Lane(lane),
                    flag,
                    intent,
                })?;
                let (name, state) = self.midi_surface().switch_display(lane, flag);
                (out, name, state)
            }
            Operation::Section(index) => {
                let Some(section) = self.document().project().sections.get(index) else {
                    return Ok((Outcome::default(), String::new()));
                };
                let name = section.name.clone();
                let out = self.execute_live(LiveOp::JumpSection {
                    section: section.id,
                    at: None,
                })?;
                (out, format!("Section {}", index + 1), name)
            }
            Operation::Tap => {
                if let Some(bpm) = self.hardware.tap() {
                    let out = self.execute_authored(ScoreEdit::SetTempo { bpm }.into())?;
                    self.set_status(format!("Tap Tempo → {bpm:.1} BPM"));
                    (out, "Tap Tempo".into(), format!("{bpm:.1} BPM"))
                } else {
                    self.set_status("Tap Tempo: tap again…");
                    (
                        Outcome::default(),
                        "Tap Tempo".into(),
                        "Tap again...".into(),
                    )
                }
            }
            Operation::Navigate(delta) => {
                let out = if self.editor.devices_focused() {
                    self.hardware.step_device_row(delta);
                    Outcome::default()
                } else {
                    let nav = self.editor.navigate(
                        self.playback.document(),
                        &self.assets,
                        navigation::Motion::By(delta),
                    );
                    self.execute_navigate(nav)?
                };
                let (name, value) = self.midi_surface().selection_display(self.status());
                (out, name, value)
            }
            Operation::Confirm => {
                let out = if self.editor.macros_focused() {
                    self.midi_learn(None)?
                } else if self.editor.devices_focused() {
                    let dev = self.editor.device_verb(
                        &self.playback,
                        &self.assets,
                        &self.hardware,
                        commands::TargetVerb::ActivateOrOpen,
                    )?;
                    self.execute_device_verb(dev)?
                } else if self.editor.deck_focused() {
                    self.execute_open_current()?
                } else {
                    self.play_or_stop_preview()?
                };
                (out, "Confirm".into(), self.status().to_owned())
            }
            Operation::Control {
                mapping,
                address,
                raw,
                continuous,
            } => {
                let params = Parameters::for_authored_edit(
                    &self.playback,
                    &self.assets,
                    self.editor.workspace().arrange().step,
                );
                let position = match self.hardware.turn(&mapping, raw, params, address) {
                    Turn::Ignore => return Ok((Outcome::default(), String::new())),
                    Turn::PickupWait(fb, label) => {
                        self.feedback.show(label.clone());
                        return Ok((
                            Outcome {
                                midi_feedback: vec![fb],
                                ..Outcome::default()
                            },
                            label,
                        ));
                    }
                    Turn::Apply(position) => position,
                };
                let change = midi::ControlMove {
                    address,
                    position,
                    continuous,
                };
                let mut out = self.apply_controller(change)?;
                let display = self.midi_surface().controller_label(
                    address,
                    position,
                    continuous && self.midi().recording() && self.playback.playing(),
                )?;
                let text = change.echo(mapping.source, display, &mut out);
                return Ok((out, text));
            }
            Operation::Note {
                channel,
                note,
                velocity,
            } => {
                let attack = self
                    .editor
                    .jam_attack(self.document().project(), note, velocity.as_f32(), true)?
                    .context("MIDI note: select a lane or Voice Rack to play")?;
                let lane = attack.lane_id;
                let mut out = self.hardware.press_note(channel, attack);
                let label = if self.midi().recording() {
                    match self.record_midi_note(note, velocity, lane) {
                        Ok(recorded) => out.merge(recorded),
                        Err(error) => self.set_status(format!("MIDI Rec skipped: {error:#}")),
                    }
                    self.status().to_owned()
                } else {
                    format!("Play {}", cadence_core::music::note_name(note))
                };
                return Ok((out, label));
            }
        };
        let label = format!("{line1} · {line2}");
        if out.midi_feedback.is_empty() {
            out.midi_feedback.push(MidiFeedback::Display {
                line1,
                line2,
                value_bar: None,
            });
        }
        Ok((out, label))
    }

    fn record_midi_note(
        &mut self,
        note: u8,
        velocity: cadence_core::domain::Velocity,
        lane: Option<Id>,
    ) -> Result<Outcome> {
        let plan = super::midi_recording::RecordedNote::prepare(
            &self.playback,
            self.editor.workspace(),
            self.midi(),
            note,
            velocity,
            lane,
        )?;
        let mut out = self.publish(plan.edit)?;
        let workspace = self.editor.workspace();
        let step = plan.step.map(|s| {
            match workspace
                .selection()
                .node()
                .filter(|_| workspace.pattern_canvas_focused())
            {
                Some(node) => s.on_node(node),
                None => s,
            }
        });
        self.hardware.finish_midi_step(step);
        if let Some(index) = plan.advance {
            self.move_cursor(Cursor::Step(index))
        }
        self.feedback.show(plan.label.clone());
        out.midi_feedback
            .push(cadence_core::midi_map::MidiFeedback::Display {
                line1: "MIDI Record".into(),
                line2: plan.label,
                value_bar: Some(velocity.to_midi_u7()),
            });
        Ok(out)
    }

    fn apply_controller(&mut self, control: midi::ControlMove) -> Result<Outcome> {
        let plan = super::midi_recording::RecordedControl::prepare(
            &self.playback,
            self.authored_parameters(),
            self.midi(),
            control,
        )?;
        let out = self.apply_parameter(plan.change)?;
        self.hardware.accept_midi_control(plan.time, plan.recorded);
        Ok(out)
    }

    pub fn midi_surface(&self) -> midi::Surface<'_> {
        midi::Surface::new(
            &self.editor,
            &self.playback,
            &self.hardware,
            self.parameters(),
        )
    }

    pub fn held_pitches(&self) -> Vec<u8> {
        self.hardware.capture().held_pitches()
    }

    pub fn midi(&self) -> &MidiState {
        self.hardware.capture().midi()
    }

    pub fn active_midi_feedback_protocol(&self) -> cadence_core::midi_map::FeedbackProtocol {
        self.hardware.active_midi_feedback_protocol()
    }

    pub fn sync_midi_feedback(&mut self, outcome: &mut Outcome) {
        if let Some(lights) = self.midi_surface().lights(false) {
            self.hardware
                .update_lights(lights, &mut outcome.midi_feedback);
        }
    }

    pub fn force_midi_feedback_sync(&mut self) -> Vec<cadence_core::midi_map::MidiFeedback> {
        let mut out = Vec::new();
        if let Some(lights) = self.midi_surface().lights(true) {
            self.hardware.update_lights(lights, &mut out)
        }
        out
    }

    fn unlearn_midi_target(&mut self) -> Result<Outcome> {
        let target = self.hardware.finish_learning().or_else(|| {
            self.midi_surface()
                .learn_target_from_focus()
                .map(|(t, _)| t)
        });
        let Some(target) = target else {
            self.set_status("No MIDI target selected to unlearn");
            return Ok(Outcome::default());
        };
        let result = self.hardware.unlearn(self.io.as_ref(), target);
        Ok(self.device_outcome(result))
    }

    fn midi_learn(&mut self, address: Option<ParamRef>) -> Result<Outcome> {
        if address.is_none() && self.hardware.finish_learning().is_some() {
            self.set_status("MIDI Learn cancelled");
            return Ok(Outcome {
                midi_feedback: vec![cadence_core::midi_map::MidiFeedback::Display {
                    line1: "Cadence".into(),
                    line2: "Learn cancelled".into(),
                    value_bar: None,
                }],
                ..Outcome::default()
            });
        }
        let (target, label) = if let Some(address) = address {
            self.midi_surface().learning_parameter(address)?
        } else if let Some(pair) = self.midi_surface().learn_target_from_focus() {
            pair
        } else {
            self.set_status(if self.editor.devices_focused() {
                match self.hardware.capture().devices().tab {
                    DevicesTab::Audio => {
                        "Switch to the MIDI tab or focus a parameter for MIDI Learn"
                    }
                    DevicesTab::Midi => "Select a MIDI mapping to re-learn or add one",
                }
            } else {
                "Focus a parameter, mixer strip, or bank launch slot to MIDI Learn"
            });
            return Ok(Outcome::default());
        };
        self.request_device(devices::DeviceChoice::Learn(target, label))
    }

    pub fn commands(&self) -> CommandView<'_> {
        CommandView::new(&self.editor, &self.playback, &self.hardware, &self.assets)
    }
    pub fn bindings(&self) -> Bindings {
        self.editor
            .bindings(self.document().project(), self.hardware.capture())
    }

    pub fn press_key(&mut self, stroke: &str) -> Result<Outcome> {
        self.key(DecodedKey {
            event: parse_key_stroke(stroke)?,
            sustain: false,
        })
    }

    pub fn press_keys<I, S>(&mut self, steps: I) -> Result<Vec<Outcome>>
    where
        I: IntoIterator<Item = S>,
        S: Into<KeyStep>,
    {
        KeySequence::from_steps(steps)?
            .0
            .into_iter()
            .map(|key| self.key(key))
            .collect()
    }

    fn press(&mut self, decoded: DecodedKey) -> Result<Outcome> {
        let key = normalize_shifted_key(decoded.event);
        match key.kind {
            KeyEventKind::Release => return Ok(self.hardware.release_note_key(key.code)),
            KeyEventKind::Press => {
                self.hardware.end_midi_gesture();
                self.playback.finish_gesture();
            }
            KeyEventKind::Repeat => {}
        }
        let before = self.editor.begin_key(key);
        let result = self
            .editor
            .route_press(
                &self.playback,
                &self.assets,
                &self.hardware,
                key,
                decoded.sustain,
            )
            .and_then(|route| self.execute_key_route(route));
        self.editor.finish_key(before);
        result
    }

    /// The active lenses expose selection and geometry. Workspace transitions
    /// remain inside the editor.
    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    pub fn devices(&self) -> &AudioDevicesState {
        self.hardware.capture().devices()
    }

    pub fn observe_audio_inventory(&mut self, inventory: cadence_core::runtime::AudioInventory) {
        self.hardware.observe_inventory(inventory)
    }

    pub fn report_midi_output_error(&mut self, error: Option<String>) {
        self.hardware.report_output_failure(error)
    }

    pub fn playback(&self) -> &Playback {
        &self.playback
    }

    pub fn build_export_request(
        &self,
        requested: PathBuf,
        mode: ExportMode,
        scope: ExportScopeKind,
        custom_bars: u32,
        sample_rate: u32,
    ) -> Result<ExportRequest> {
        file_hub::export::Export::suggested(requested, mode, scope, custom_bars, sample_rate)
            .prepare(&self.durable_document(), &self.playback)
    }

    fn request_device(&mut self, choice: devices::DeviceChoice) -> Result<Outcome> {
        use crate::controller::hardware::DeviceResolution;
        match self.hardware.choose_device(self.io.as_ref(), choice)? {
            DeviceResolution::Applied(update) => Ok(self.device_outcome(*update)),
            DeviceResolution::Review(plan) => {
                self.editor
                    .open_confirm_overlay(ConfirmAction::MidiMappings(plan));
                self.feedback.clear();
                Ok(Outcome::default())
            }
        }
    }

    fn device_outcome(&mut self, change: devices::DeviceUpdate) -> Outcome {
        let mut outcome = change.outcome;
        if !change.message.is_empty() {
            self.feedback.show(change.message);
        }
        if change.refresh_feedback {
            outcome
                .midi_feedback
                .extend(self.force_midi_feedback_sync())
        }
        outcome
    }

    pub fn overlay_stamp(&self) -> Option<state::OverlayStamp> {
        self.editor.overlays().stamp(
            self.document(),
            &self.assets,
            self.config(),
            self.editor.workspace().arrange().event,
        )
    }

    fn dialog_context(&self) -> file_hub::DialogContext {
        file_hub::DialogContext {
            sheet: self.overlay_stamp(),
            document: self.durable_document().stamp(),
            rack: self
                .editor
                .workspace()
                .active_voice_rack(self.document().project()),
            midi: self.hardware.preferences().midi_generation(),
            take: self.playback.takes().stamp(),
            grooves: self.assets.groove_generation(),
            region: self.playback.playing_loop(),
        }
    }

    pub fn is_file_dialog_current(&self, request: &FileDialogRequest) -> bool {
        request.current(self.editor.overlays(), &self.dialog_context())
    }

    fn issue_dialog(&mut self, target: file_hub::DialogTarget) -> Result<Outcome> {
        let result =
            self.editor
                .issue_dialog(self.playback.document(), self.dialog_context(), target)?;
        self.feedback.show("Opening native OS file dialog…".into());
        Ok(result)
    }

    fn file_defaults(&self) -> file_hub::Defaults<'_> {
        file_hub::Defaults {
            listing: file_hub::Listing {
                io: self.io.as_ref(),
                doc: self.document(),
                config: self.config(),
                assets: &self.assets,
            },
            rack: self
                .editor
                .workspace()
                .active_voice_rack(self.document().project()),
            profile: self.hardware.active_midi_profile().id,
        }
    }

    fn file_operation(&mut self, op: file_hub::Operation) -> Result<Outcome> {
        use file_hub::{FileEntryKind as Kind, Operation::*};
        let preset = match op {
            Dialog => return self.issue_dialog(file_hub::DialogTarget::Hub),
            Project(path) => return self.request_open_project(path),
            SaveProject(path) => return self.save_document(document::SaveRequest::Hub(path)),
            ChosenProject(file) => return self.save_document(document::SaveRequest::Chosen(file)),
            SaveTake(dest) => return self.save_take(dest),
            SaveAsset(save) => return self.save_asset(save),
            Export(export) => return self.request_export(export),
            PresetId(id) => self
                .assets
                .presets()
                .find(&id)
                .context("Preset no longer available")?
                .to_preset(),
            Import(path) => match self.file_defaults().listing.identify(&path)? {
                Kind::Take => return self.execute_session(SessionOp::LoadTake { path }),
                Kind::Json => {
                    if self.document().dirty() {
                        self.io
                            .load_document(&path)
                            .with_context(|| format!("Cannot open {}", path.display()))?;
                    }
                    return self.request_open_project(path);
                }
                Kind::Project => return self.request_open_project(path),
                kind @ (Kind::MidiProfile | Kind::FilterGrooveBank) => {
                    let outcome = if matches!(kind, Kind::MidiProfile) {
                        self.load_midi_profile_from_path(&path)?
                    } else {
                        self.execute_session(SessionOp::LoadGrooveBank { path })?
                    };
                    self.editor.finish_import();
                    return Ok(outcome);
                }
                Kind::RackPreset => self.io.load_preset(&path)?,
                _ => bail!(
                    "Unrecognized or malformed Cadence JSON file {}",
                    path.display()
                ),
            },
        };
        let rack = self.voice_target(None)?;
        let out = self.install_preset(rack, preset)?;
        self.editor.finish_import();
        if self.editor.detail_rack() != Some(RackRef::Rack(rack)) || !self.editor.deck_focused() {
            if let Err(error) = self.visit(Visit::Rack(RackRef::Rack(rack))) {
                self.feedback.append(&format!(" · {error:#}"));
            }
        }
        Ok(out)
    }

    fn request_export(&mut self, request: file_hub::export::Export) -> Result<Outcome> {
        let export = request.prepare(&self.durable_document(), &self.playback)?;
        self.set_status(format!("Exporting {}...", export.path().display()));
        Ok(Outcome {
            export: Some(export),
            ..Outcome::default()
        })
    }

    pub fn document(&self) -> &Document {
        self.playback.document()
    }

    pub fn assets(&self) -> &AssetCatalogs {
        &self.assets
    }

    pub fn layout(&self) -> &layout::Layout {
        self.editor.workspace().layout()
    }

    /// The application owns the handoff to playback and MIDI. The editor
    /// resolves the musical selection and reports its effect on other owners.
    fn move_cursor(&mut self, cursor: Cursor) {
        let heard = self.playback.follow_position();
        let effect = self.editor.move_cursor(
            self.playback.document(),
            Parameters::for_edit(
                &self.playback,
                &self.assets,
                self.editor.workspace().arrange().step,
            ),
            cursor,
            heard,
        );
        self.finish_selection(effect);
    }

    fn interrupt_follow(&mut self) {
        if self.editor.input().mode() != WorkspaceMode::Jam {
            self.playback.suspend_follow();
        }
    }

    fn finish_selection(&mut self, effect: workspace::CursorEffect) {
        use workspace::CursorEffect;
        match effect {
            CursorEffect::Moved => {}
            CursorEffect::LeaveFollow => self.interrupt_follow(),
            CursorEffect::MixerSelected => self.feedback.show(
                self.editor
                    .workspace()
                    .mixer_slot_status(self.document().project()),
            ),
            CursorEffect::ResetPickup => self.hardware.reset_midi_pickup(),
            CursorEffect::MacroSelected(index) => {
                self.feedback.show(
                    self.parameters()
                        .macro_slot_status(index, self.editor.workspace().macros().binding()),
                );
            }
        }
    }

    fn sync_viewports(&mut self) {
        self.editor.sync_viewports(
            self.playback.document().project(),
            self.playback.follow().mode(),
            self.playback.playback_clock(self.playback.transport().step),
        );
    }

    fn change_follow(&mut self, intent: SwitchIntent) -> Outcome {
        use cadence_core::follow::FollowMode;
        let mode = self.playback.change_follow(intent);
        self.set_status(match mode {
            FollowMode::Off => "Follow off · viewport uses editing position",
            FollowMode::Active => "Follow on · viewport tracks playhead",
            FollowMode::Suspended => "Follow suspended at playhead",
        });
        Outcome::default()
    }

    fn reframe(&mut self, operation: WorkspaceOp) -> Result<Outcome> {
        use workspace::TileUpdate;
        if matches!(operation, WorkspaceOp::Back) && self.playback.is_any_auditioning() {
            return self.stop_audition();
        }
        match self
            .editor
            .reframe(self.playback.document(), &self.assets, operation)?
        {
            TileUpdate::Visit(destination) => return self.visit(destination),
            TileUpdate::Restore(origin) => {
                self.feedback.clear();
                if self
                    .editor
                    .restore_origin(self.playback.document(), *origin)
                {
                    self.finish_selection(workspace::CursorEffect::LeaveFollow);
                }
                self.hardware.reset_midi_pickup();
            }
            TileUpdate::Focus(message) => {
                self.hardware.reset_midi_pickup();
                self.feedback.navigated(message);
            }
            TileUpdate::Message(message) => self.feedback.show(message),
            TileUpdate::Unchanged => {}
        }
        Ok(Outcome::default())
    }

    fn dismiss(&mut self) -> Result<Outcome> {
        use state::Dismissal;
        if let Some(top) = self.editor.overlays().top() {
            self.feedback.dismissing(top);
        }
        let stage = self
            .editor
            .overlays()
            .radial()
            .is_some_and(RadialMenuState::reviewing_stage);
        match self.editor.dismiss(self.playback.document()) {
            Dismissal::CancelConfirmation => self.confirm(ConfirmVerb::Cancel),
            Dismissal::CancelPreview => self.cancel_active_preview_browser(),
            Dismissal::CloseBrowser => self.close_browser(),
            Dismissal::RestoreWorkflow => self.audition(AuditionRequest::EndPreview),
            Dismissal::RestorePrompt => {
                self.feedback.close_radial();
                if stage {
                    self.set_status("Still staging · finish or discard the staged changes");
                }
                Ok(Outcome::default())
            }
            Dismissal::ReleaseNotes => Ok(self.hardware.release_held()),
            Dismissal::StopAudition if self.playback.is_any_auditioning() => self.stop_audition(),
            Dismissal::RestoreSearch | Dismissal::StopAudition | Dismissal::Done => {
                Ok(Outcome::default())
            }
        }
    }

    fn change_performance_mode(&mut self, enabled: bool) -> Result<Outcome> {
        if enabled == (self.editor.input().mode() == WorkspaceMode::Jam) {
            return Ok(Outcome::default());
        }
        let mut outcome = self.cancel_active_preview_browser()?;
        let label = self
            .editor
            .set_performance_mode(self.playback.document().project(), enabled);
        if !enabled {
            outcome.merge(self.hardware.release_held());
            if self.playback.preview_audition_rack().is_some() {
                outcome.merge(self.stop_preview());
            }
        }
        self.feedback.show(label);
        Ok(outcome)
    }

    fn sample_command(
        &mut self,
        target: cadence_core::rack::ModuleSampleKey,
        command: SampleCommand,
    ) -> Result<Outcome> {
        let workspace = self.editor.workspace();
        let addressed = workspace.sample_deck_focused()
            && workspace.sample_target_at(self.document().project(), None)
                == Some((target.rack_id, target.zone_id, target.module_id));
        if command.needs_lens() && !addressed {
            let frames = self
                .assets
                .resolved()
                .sample(target)
                .map_or(0, |sample| sample.frames);
            self.visit(Visit::Sample {
                key: target,
                frames,
            })?;
        }
        let outcome = command.resolve(&mut self.editor, &self.playback, &self.assets, target)?;
        self.execute_sample_outcome(outcome)
    }

    fn reveal_target(&mut self) -> Result<bool> {
        let Some(outcome) = self.editor.pointed_subject(
            self.playback.document(),
            &self.assets,
            Parameters::for_edit(
                &self.playback,
                &self.assets,
                self.editor.workspace().arrange().step,
            ),
        ) else {
            return Ok(false);
        };
        self.execute_reveal_outcome(outcome)?;
        Ok(true)
    }

    fn visit(&mut self, destination: Visit) -> Result<Outcome> {
        if let Some(visit) = self.editor.visit(
            self.playback.document(),
            destination,
            Parameters::for_edit(
                &self.playback,
                &self.assets,
                self.editor.workspace().arrange().step,
            ),
        )? {
            self.finish_selection(visit.cursor);
            self.hardware.reset_midi_pickup();
            self.feedback.navigated(visit.message);
        }
        Ok(Outcome::default())
    }

    /// Attach the host's locked session. Only an interactive open supplies a recent file.
    pub fn attach_session(
        &mut self,
        takes: PathBuf,
        recent: Option<&Path>,
    ) -> Result<Option<String>> {
        self.playback.attach_journal_directory(takes)?;
        Ok(recent
            .and_then(|path| {
                self.hardware
                    .record_recent_project(self.io.as_ref(), path)
                    .err()
            })
            .map(|e| format!("{e:#}")))
    }

    /// Install validated host preferences before processing user input.
    pub fn apply_config(&mut self, config: UserConfig) -> Result<()> {
        self.activate_config(config.try_into()?)
    }

    fn activate_config(&mut self, preferences: preferences::Preferences) -> Result<()> {
        let config = preferences.get();
        self.hardware.check_config(config)?;
        let layout = self.editor.workspace().prepare_config_layout(
            self.document().project(),
            config.default_preset,
            config.show_output_monitor,
        )?;
        self.playback.apply_device_preferences(
            config.auto_record_takes,
            config.default_follow == cadence_core::follow::FollowMode::Active,
            self.io.as_ref(),
        )?;
        self.editor
            .accept_configuration(self.playback.document(), layout, config);
        if let Some(change) = self
            .hardware
            .accept_preferences(self.io.as_ref(), preferences)
        {
            self.refresh_preset_roots(change);
        }
        self.sync_viewports();
        Ok(())
    }

    fn refresh_preset_roots(&mut self, change: preferences::PresetRootsChanged) {
        self.assets.preset_roots_changed(
            change,
            self.io.as_ref(),
            self.playback.document(),
            self.hardware.config(),
        );
        self.editor.reconcile_presets(self.assets.presets());
    }

    pub fn set_config_persist_on_change(&mut self, enabled: bool) {
        self.hardware.persist_automatically(enabled)
    }

    pub fn persist_window_state(
        &mut self,
        width: u32,
        height: u32,
        maximized: bool,
        fullscreen: bool,
    ) {
        if let Err(error) =
            self.hardware
                .remember_window(self.io.as_ref(), width, height, maximized, fullscreen)
        {
            self.feedback
                .show(format!("Window preferences not saved: {error:#}"));
        }
    }

    pub fn config_dirty(&self) -> bool {
        self.hardware.preferences().dirty()
    }

    fn change_preference(&mut self, change: preferences::Change) -> Result<Outcome> {
        use preferences::{Change, Effect};
        let directory = matches!(change, Change::Directory(..));
        let effect = self.hardware.adjust_preference(
            self.io.as_ref(),
            change,
            self.editor.workspace().monitor_visible(),
        )?;
        if directory {
            self.editor.finish_setting_directory(self.hardware.config());
        }
        let mut out = Outcome::default();
        let label = match effect {
            Effect::Unchanged => return Ok(out),
            Effect::Message(label) => label,
            Effect::SampleDirectory(label) => {
                self.reload_sample_library_from_config();
                out.samples_changed = true;
                format!("{label} · {} samples indexed", self.assets.sample_count())
            }
            Effect::PresetDirectory(label, change) => {
                self.refresh_preset_roots(change);
                format!(
                    "{label} · {} presets discovered",
                    self.assets.presets().entries().len()
                )
            }
            Effect::Preset(index) => {
                return self.execute_studio(StudioCommand::LayoutPreset(index))
            }
            Effect::Monitor(visible) => {
                out = self.execute_view(ViewOp::set_monitor(visible))?;
                self.hardware.remember_monitor(visible);
                return Ok(out);
            }
            Effect::Follow(mode) => {
                out = self.execute_live(LiveOp::set_follow(
                    mode == cadence_core::follow::FollowMode::Active,
                ))?;
                format!("Default follow: {}", mode.label())
            }
            Effect::RecordTakes(armed) => {
                out = self.execute_live(LiveOp::set_take_armed(armed))?;
                self.hardware.remember_take_arming(armed);
                format!(
                    "Auto-record takes: {} (live take {})",
                    if armed { "on" } else { "off" },
                    if self.playback.takes().is_armed() {
                        "armed"
                    } else {
                        "disarmed"
                    }
                )
            }
            Effect::ProjectTiming(change) => {
                let plan = change.plan(self.document().authored_project())?;
                return self.publish_optional(plan);
            }
        };
        self.feedback.show(label);
        Ok(out)
    }

    pub fn config(&self) -> &cadence_core::config::UserConfig {
        self.hardware.config()
    }

    /// Publish a transient message from a command or host event.
    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.feedback.show(msg.into());
    }

    pub fn status(&self) -> &str {
        self.feedback
            .status(self.hardware.capture(), self.playback.takes())
    }

    pub fn prepend_status_warning(&mut self, warning: impl Into<String>) {
        self.feedback.prepend_warning(warning.into());
    }

    fn sync_loaded_samples(&mut self) {
        self.assets
            .sync_score(self.playback.document().compiled(), self.io.as_ref());
    }

    pub fn prepare_take_samples(
        &mut self,
        scores: &[(u64, ScoreWindow)],
    ) -> Result<Vec<SampleBank>> {
        let report = self.assets.take_samples(scores, self.io.as_ref());
        report
            .ensure_ready()
            .context("Take needs unavailable samples. Open it with --project in its folder")?;
        Ok(report.segments)
    }

    pub fn required_sample_issues(&self) -> Vec<&SampleIssue> {
        self.assets
            .resolved()
            .required_issues(self.playback.document().compiled())
    }
    pub fn ready(&self) -> bool {
        self.assets.ready(self.document().compiled())
    }
    pub fn ensure_samples_ready(&self) -> Result<()> {
        self.assets
            .resolved()
            .ensure_ready(self.playback.document().compiled())
    }
    fn reload_sample_library_from_config(&mut self) {
        self.assets.rediscover_samples(
            self.io.as_ref(),
            self.playback.document().save_path(),
            self.hardware.config(),
        );
        self.sync_loaded_samples();
    }

    /// Single authoritative dirty-checked quit flow shared by Action Palette,
    /// OS window close (`CloseRequested`), and macOS `Cmd+Q` / `Cmd+W`.
    fn request_quit(&mut self) -> Outcome {
        if self.offer_recording_recovery() {
            return Outcome::default();
        }
        if let Err(error) = self.hardware.capture().recording().require_inactive() {
            self.feedback.show(error.to_string());
            return Outcome::default();
        }
        let mut out = match self.cancel_active_preview_browser() {
            Ok(out) => out,
            Err(error) => {
                self.feedback
                    .show(format!("Cannot close preview: {error:#}"));
                return Outcome::default();
            }
        };
        self.editor.dismiss_transient_modals();
        out.merge(self.hardware.release_held());
        if let Err(error) = self.playback.takes().require_saved_recovery() {
            self.feedback.show(format!("{error:#}"));
        } else if self.document().dirty() {
            self.editor.open_confirm_overlay(ConfirmAction::Quit);
        } else if let Err(error) = self
            .playback
            .finish_take_for_exit(self.hardware.capture().recording(), self.io.as_ref())
        {
            self.feedback.show(format!("{error:#}"));
        } else {
            out.quit = true;
        }
        out
    }

    /// Immediately silence all ringing voices & FX tails at the current step and clear overload latches.
    fn apply_audio_panic(&mut self) -> Result<Outcome> {
        let mut out = self.hardware.release_all_notes();
        if self.playback.is_any_auditioning() {
            let stopped = self.stop_audition()?;
            out.merge(stopped);
        }
        out.merge(self.stop_preview());
        let step = self.playback.transport().step;
        self.playback.pause_transport();
        if let Some(command) = self.hardware.audio_panic() {
            out.recording_command = Some(command);
        }
        out.transport.push(TransportIntent::Reset { step });
        self.set_status("Audio Panic · silenced all voices & FX tails · overload latch cleared");
        Ok(out)
    }

    fn apply_restart_audio(&mut self) -> Result<Outcome> {
        self.hardware.restart_audio()?;
        self.set_status("Restarting audio engine stream…");
        Ok(Outcome {
            audio_restart: true,
            ..Outcome::default()
        })
    }

    fn apply_rescan_audio(&mut self) -> Result<Outcome> {
        self.set_status("Rescanning OS audio & MIDI devices…");
        Ok(Outcome {
            audio_rescan: true,
            midi_rescan: true,
            ..Outcome::default()
        })
    }

    /// Resolve the same project-local resources for initial and in-session opens.
    /// Batch sessions use configured search paths without applying interactive
    /// settings such as the default layout or automatic take recording.
    pub fn start_session(
        source: SessionSource,
        io: Arc<dyn HostIo>,
        config: &UserConfig,
        preset_dirs: Vec<PathBuf>,
        sample_roots: SampleRoots,
    ) -> Result<Self> {
        let IncomingSong {
            project,
            flags,
            destination,
            catalogs,
            status,
            ..
        } = source.prepare(
            io.as_ref(),
            config,
            playback::assets::PresetSearch::Directories(&preset_dirs),
        )?;
        let library =
            sample_roots.discover(io.as_ref(), destination.path(), catalogs.base(), config);
        let assets = AssetCatalogs::new(library, catalogs, preset_dirs, sample_roots);
        let preferences = preferences::Preferences::try_from(UserConfig {
            preset_dirs: config.preset_dirs.clone(),
            sample_dirs: config.sample_dirs.clone(),
            ..UserConfig::default()
        })?;
        let mut app = Self::with_assets(project, flags, destination, assets, io, preferences)?;
        app.set_config_persist_on_change(false);
        if let Some(status) = status {
            app.set_status(status);
            app.surface_groove_warnings();
        }
        Ok(app)
    }

    fn apply_reload_samples(&mut self) -> Result<Outcome> {
        let mut out = self.cancel_active_preview_browser()?;
        self.assets.invalidate_samples();
        self.sync_loaded_samples();
        self.set_status(format!(
            "Reloaded samples · {} unavailable",
            self.assets.resolved().issues().len()
        ));
        out.samples_changed = true;
        Ok(out)
    }

    fn save_asset(&mut self, save: dispatch::AssetSave) -> Result<Outcome> {
        use playback::assets::publication::Publication;
        let publication = save.publish(
            self.durable_document(),
            self.editor.overlays(),
            self.editor
                .workspace()
                .active_voice_rack(self.document().authored_project()),
            &self.hardware,
            self.io.as_ref(),
        )?;
        let mut outcome = Outcome::default();
        match publication {
            Publication::Confirm(plan) => self
                .editor
                .open_confirm_overlay(ConfirmAction::ReplaceAsset(plan)),
            Publication::Preset {
                name,
                target,
                finished_draft,
            } => {
                self.assets.preset_saved(
                    self.io.as_ref(),
                    self.playback.document(),
                    self.hardware.config(),
                );
                let mut message = format!("Saved Rack preset '{name}' → {}", target.display());
                if finished_draft {
                    if self.editor.close_workflow(self.playback.document()) {
                        self.finish_selection(workspace::CursorEffect::LeaveFollow);
                    }
                    match self.stop_audition() {
                        Ok(stopped) => outcome.merge(stopped),
                        Err(error) => {
                            message.push_str(&format!(" · could not stop audition: {error:#}"))
                        }
                    }
                    outcome.merge(self.stop_preview());
                }
                self.feedback.show(message);
            }
            Publication::Profile { profile, target } => {
                let message = self.hardware.install_midi_profile(
                    self.io.as_ref(),
                    profile,
                    &target,
                    format!("Saved MIDI profile → {}", target.display()),
                );
                self.feedback.show(message);
            }
        }
        Ok(outcome)
    }

    /// Save a self-contained portable project bundle (`project.json` + copied `samples/`).
    fn save_bundle(&mut self, target_dir: &Path) -> Result<cadence_core::store::BundleReport> {
        let durable = self.durable_document();
        let target_dir = durable.resolve_output_path(target_dir)?;
        let bundle = durable.portable_bundle()?;
        let report = self.io.save_portable_bundle(&bundle, &target_dir)?;
        let missing_note = if report.missing_samples.is_empty() {
            String::new()
        } else {
            format!(" ({} missing)", report.missing_samples.len())
        };
        self.set_status(format!(
            "Bundled → {} ({} sample{}{})",
            report.project_path.display(),
            report.samples_copied,
            if report.samples_copied == 1 { "" } else { "s" },
            missing_note
        ));
        if let Err(error) = self
            .hardware
            .record_recent_project(self.io.as_ref(), &report.project_path)
        {
            self.feedback.prepend_warning(format!("{error:#}"));
        }
        Ok(report)
    }

    /// Activate a loaded profile and retain pending settings on a configuration write error.
    fn load_midi_profile_from_path(&mut self, path: &Path) -> Result<Outcome> {
        let profile = self.io.as_ref().load_midi_profile(path)?;
        let message = format!(
            "Loaded MIDI profile '{}' ({} bindings)",
            profile.name,
            profile.mappings.len()
        );
        let status = self
            .hardware
            .install_midi_profile(self.io.as_ref(), profile, path, message);
        self.set_status(status);
        Ok(Outcome {
            midi_feedback: self.force_midi_feedback_sync(),
            ..Outcome::default()
        })
    }

    /// Interactive requests check dirty state before the document transition.
    /// Explicit host commands and confirmed requests already carry authorization.
    fn request_open_project(&mut self, path: PathBuf) -> Result<Outcome> {
        if !self.document().dirty() {
            return self.open_source(SessionSource::Open(path));
        }
        let action = if self.io.is_external_song(&path) {
            ConfirmAction::ImportExternal {
                label: find_import_format_for_path(self.io.as_ref(), &path)
                    .map_or("external song", |spec| spec.label),
                path,
            }
        } else {
            ConfirmAction::Open(path)
        };
        self.editor.open_confirm_overlay(action);
        Ok(Outcome::default())
    }

    fn request_new_project(&mut self) -> Result<Outcome> {
        if !self.document().dirty() {
            return self.apply_new(None);
        }
        self.editor.open_confirm_overlay(ConfirmAction::New(None));
        self.set_status("Save unsaved changes before starting a new project?");
        Ok(Outcome::default())
    }

    pub fn controls(&self) -> Controls<'_> {
        Controls::new(
            self.editor.workspace(),
            self.parameters(),
            self.document().flags(),
        )
    }

    pub fn parameters(&self) -> Parameters<'_> {
        Parameters::for_edit(
            &self.playback,
            &self.assets,
            self.editor.workspace().arrange().step,
        )
    }

    fn authored_parameters(&self) -> Parameters<'_> {
        Parameters::for_authored_edit(
            &self.playback,
            &self.assets,
            self.editor.workspace().arrange().step,
        )
    }

    fn apply_parameter(&mut self, change: Change) -> Result<Outcome> {
        match change {
            Change::Write(edit) => self.publish(edit),
            Change::Manual { edit, addresses } => {
                let out = self.publish(edit)?;
                let mut previous = None;
                for address in addresses.into_iter().flatten() {
                    if let Some(suffix) = self.parameters().macro_override_status_suffix(address) {
                        if previous.as_ref() != Some(&suffix) {
                            self.feedback.append(&suffix);
                            previous = Some(suffix);
                        }
                    }
                }
                Ok(out)
            }
            Change::Live { rides, label } => {
                let outcome = self.playback.perform_rides(rides)?;
                self.feedback.show(label);
                Ok(outcome)
            }
            Change::Notice(message) => {
                self.feedback.show(message);
                Ok(Outcome::default())
            }
            Change::Unchanged => Ok(Outcome::default()),
        }
    }

    fn report_live(&mut self, update: LiveUpdate) -> Outcome {
        let mut out = Outcome::default();
        let message = match update {
            LiveUpdate::Notice(message) => message,
            LiveUpdate::Scheduled { label, id } => {
                out.changed = true;
                self.playback.describe_landing(&label, id)
            }
            LiveUpdate::Fired {
                at,
                moved_to,
                stopped_solo,
            } => {
                if stopped_solo {
                    self.assets.cancel_sample_audition();
                    out = self.hardware.release_held();
                    out.audition = Some(crate::AuditionCommand::Stop);
                    out.transport
                        .push(cadence_core::runtime::TransportIntent::Play { playing: false });
                }
                if let Some(step) = moved_to {
                    self.move_cursor(Cursor::Score(None, step));
                    out.transport
                        .push(cadence_core::runtime::TransportIntent::Seek { step: at });
                }
                out.changed = true;
                if self.playback.performance().playing {
                    format!(
                        "The staged change lands at {} (in {} beats)",
                        self.playback.transport_step_position_label(at),
                        cadence_core::live::beats_until_in(
                            self.playback.performance().next_step,
                            at,
                            &self.document().project().bar_map()
                        )
                    )
                } else {
                    "Applied the staged change".into()
                }
            }
        };
        self.set_status(message);
        out
    }

    fn change_mix(
        &mut self,
        target: MixTarget,
        flag: MixFlag,
        intent: SwitchIntent,
    ) -> Result<Outcome> {
        let update = match target {
            MixTarget::Lane(id) => self.playback.switch_lane(id, flag, intent)?,
            MixTarget::Rack(rack) => self.playback.switch_rack(rack, flag, intent)?,
            MixTarget::Zone { rack, zone } => {
                return self.execute_authored(
                    RackOp::SetZoneSwitch {
                        rack,
                        zone,
                        flag,
                        intent,
                    }
                    .into(),
                );
            }
        };
        Ok(self.report_live(update))
    }

    fn change_bypass(&mut self, target: BypassTarget, intent: SwitchIntent) -> Result<Outcome> {
        match target.plan(self.document(), intent)? {
            dispatch::mixer::Bypass::MuteRack(rack) => self.change_mix(
                MixTarget::Rack(RackRef::Rack(rack)),
                MixFlag::Mute,
                SwitchIntent::Toggle,
            ),
            dispatch::mixer::Bypass::Edit(edit) => self.publish(*edit),
        }
    }

    fn load_preset(&mut self, rack: Id, spec: &str) -> Result<Outcome> {
        let preset = self.assets.resolve_rack_preset(self.io.as_ref(), spec)?;
        self.install_preset(rack, preset)
    }

    fn install_preset(
        &mut self,
        rack: Id,
        preset: cadence_core::presets::RackPreset,
    ) -> Result<Outcome> {
        let refresh = preset.patch.has_samplers();
        let mut outcome = self.publish(self.document().install_preset(rack, preset)?)?;
        if refresh {
            if !outcome.samples_changed {
                self.sync_loaded_samples();
                outcome.samples_changed = true;
            }
            let missing = self.assets.missing_in_rack(rack);
            if missing > 0 {
                self.feedback.append(&format!(
                    " ({missing} missing sample{} — check Assets)",
                    if missing == 1 { "" } else { "s" }
                ));
            }
        }
        Ok(outcome)
    }

    fn voice_target(&self, rack: Option<Id>) -> Result<Id> {
        self.editor
            .workspace()
            .resolve_voice_rack_id(self.document().authored_project(), rack)
    }

    fn add_zone(&mut self, rack: Option<Id>, change: ZoneAddition) -> Result<Outcome> {
        let id = self.voice_target(rack)?;
        let plan = self.playback.document().plan_zone_addition(
            id,
            change,
            &mut self.assets,
            self.io.as_ref(),
        )?;
        self.publish(plan)
    }

    fn edit_zone(
        &mut self,
        rack: Option<Id>,
        zone: Option<u16>,
        change: ZoneEdit,
    ) -> Result<Outcome> {
        let id = self.voice_target(rack)?;
        let doc = self.playback.document();
        let zone = zone
            .or_else(|| {
                self.editor
                    .workspace()
                    .active_rack_zone(doc.authored_project(), id)
                    .map(|z| z.id)
            })
            .context("Active zone missing")?;
        let plan = doc.plan_zone_edit(
            id,
            zone,
            change,
            self.editor.input().drag(),
            &mut self.assets,
            self.io.as_ref(),
        )?;
        self.publish(plan)
    }

    fn create_rack(
        &mut self,
        name: String,
        role: RackRole,
        sound: Option<workflow::SoundChoice>,
    ) -> Result<Outcome> {
        let voice = if role.is_voice() {
            let choice = sound.unwrap_or(workflow::SoundChoice::Template(RackTemplate::Synth));
            Some(
                self.assets
                    .materialize_sound_choice(self.io.as_ref(), &choice, false)?,
            )
        } else {
            None
        };
        self.publish(self.document().create_rack(name, role, voice)?)
    }

    fn score_planner(&self) -> dispatch::score::ScorePlanner<'_> {
        dispatch::score::ScorePlanner {
            document: self.document(),
            score: self.editor.workspace().arrange(),
            parameters: self.authored_parameters(),
            drag: self.editor.input().drag(),
        }
    }

    /// A returned render can only land on its bound document and destination.
    pub fn complete_bounce(
        &mut self,
        request: &BounceRequest,
        duration_sec: f64,
    ) -> Result<Outcome> {
        let landing = request.landing(duration_sec);
        let edit = self.durable_document().plan_landing(landing)?;
        self.publish(edit)
    }

    fn publish_optional(&mut self, edit: Option<document::SongEdit>) -> Result<Outcome> {
        match edit {
            Some(edit) => self.publish(edit),
            None => Ok(Outcome::default()),
        }
    }

    fn publish(&mut self, edit: document::SongEdit) -> Result<Outcome> {
        self.with_authored_song(|app| app.publish_authored(edit))
    }

    fn publish_authored(&mut self, edit: document::SongEdit) -> Result<Outcome> {
        let document::PublishedEdit {
            suspend,
            mut outcome,
            previous,
            sample,
            result,
            message,
        } = self.playback.publish(edit, self.editor.workspace())?;
        if let Some(generated) = sample {
            self.assets.register_generated(generated);
        }
        if outcome.samples_changed {
            self.sync_loaded_samples();
        }
        if suspend {
            self.interrupt_follow();
        }
        self.present_edit(previous.as_ref(), result, message);
        self.sync_viewports();
        self.reconcile_audition(&mut outcome);
        Ok(outcome)
    }

    fn present_edit(
        &mut self,
        previous: Option<&Project>,
        result: workspace::EditResult,
        message: String,
    ) {
        let destination = self
            .editor
            .accept_edit(&self.playback, &self.assets, previous, result);
        let reveal = destination.map(|target| self.visit(target));
        self.feedback.show(message);
        if let Some(Err(error)) = reveal {
            self.feedback
                .append(&format!(" · could not open lens · {error:#}"));
        }
    }

    fn change_history(&mut self, step: HistoryStep) -> Result<Outcome> {
        if self.playback.document().peek_step(step).is_none() {
            self.set_status(match step {
                HistoryStep::Undo => "Nothing to undo",
                HistoryStep::Redo => "Nothing to redo",
            });
            return Ok(Outcome::default());
        }
        self.with_authored_song(|app| app.change_history_authored(step))
    }

    fn change_history_authored(&mut self, step: HistoryStep) -> Result<Outcome> {
        let change = self.playback.step_history(
            step,
            self.editor.workspace().selection(),
            self.assets.preset_search(),
            self.hardware.capture().recording(),
            self.hardware.config(),
            self.io.as_ref(),
        )?;
        let mut out = match change {
            playback::HistoryChange::Empty => {
                self.set_status(match step {
                    HistoryStep::Undo => "Nothing to undo",
                    HistoryStep::Redo => "Nothing to redo",
                });
                return Ok(Outcome::default());
            }
            playback::HistoryChange::Document(catalogs) => self.enter_document(catalogs),
            playback::HistoryChange::Song {
                previous,
                restored,
                catalogs,
            } => {
                if follow::material_changed(&previous, self.document().authored_project()) {
                    self.interrupt_follow();
                }
                let samples_changed = catalogs.is_some()
                    || document::sample_bindings_changed(&previous, self.document().project());
                if let Some(catalogs) = catalogs {
                    self.assets.install_project(self.io.as_ref(), catalogs);
                }
                if samples_changed {
                    self.sync_loaded_samples();
                }
                self.editor.restore_history(
                    &self.playback,
                    &self.assets,
                    &previous,
                    restored,
                    step,
                );
                let mut out = self.hardware.release_held();
                out.changed = true;
                out.samples_changed = samples_changed;
                out
            }
        };
        self.set_status(match step {
            HistoryStep::Undo => "Undid one musical transaction",
            HistoryStep::Redo => "Redid one musical transaction",
        });
        self.reconcile_audition(&mut out);
        Ok(out)
    }

    fn replace_document(
        &mut self,
        project: Project,
        flags: LiveFlags,
        catalogs: playback::assets::ProjectCatalogs,
        destination: DocumentPath,
    ) -> Result<Outcome> {
        let is_new = matches!(destination, DocumentPath::Suggested(_));
        self.playback.replace_document(
            project,
            flags,
            &catalogs,
            destination,
            self.hardware.capture().recording(),
            self.io.as_ref(),
        )?;
        let out = self.enter_document(catalogs);
        self.set_status(if is_new {
            "New material workspace"
        } else {
            "Opened retained definitions and relationships"
        });
        self.surface_groove_warnings();
        Ok(out)
    }

    fn surface_groove_warnings(&mut self) {
        let warnings = self.assets.filter_grooves().warnings();
        if !warnings.is_empty() {
            self.feedback.prepend_warning(warnings.join(" · "));
        }
    }

    fn enter_document(&mut self, catalogs: playback::assets::ProjectCatalogs) -> Outcome {
        self.assets.install_project(self.io.as_ref(), catalogs);
        self.sync_loaded_samples();
        self.editor.reset_document(self.playback.document());
        let mut out = self.hardware.release_all_notes();
        out.changed = true;
        out.samples_changed = true;
        out.project_boundary = true;
        out.merge(self.stop_preview());
        out.transport.push(TransportIntent::Reset { step: 0 });
        out
    }

    fn stop_preview(&mut self) -> Outcome {
        self.playback.stop_preview();
        self.assets.cancel_sample_audition();
        self.feedback.finish_preview();
        Outcome {
            audition: Some(AuditionCommand::Stop),
            ..Outcome::default()
        }
    }

    /// Bind a host enqueue result to the active preview. A rejected request
    /// has no generation and clears just that preview's feedback.
    pub fn preview_enqueued(&mut self, generation: Option<u32>) {
        if self.playback.mark_preview(generation) {
            self.feedback.finish_preview();
        }
    }

    fn audition(&mut self, request: AuditionRequest) -> Result<Outcome> {
        use preview::AuditionPlan;
        let preset_id = self
            .editor
            .overlays()
            .preset_browser()
            .and_then(|p| p.selected_item())
            .map(|item| item.id.as_str());
        let plan = request.resolve(
            &self.playback,
            self.editor.workspace(),
            &self.assets,
            preset_id,
        )?;
        match plan {
            AuditionPlan::Silent => Ok(Outcome::default()),
            AuditionPlan::Notice(message) => {
                self.feedback.show(message);
                Ok(Outcome::default())
            }
            AuditionPlan::StopPreview => Ok(self.stop_preview()),
            AuditionPlan::Voice(voice) => {
                let (mut out, message, release) = self.playback.preview_voice(voice)?;
                self.assets.cancel_sample_audition();
                if release {
                    out.merge(self.hardware.release_held());
                }
                match message {
                    Some(banner) => self.feedback.preview(banner),
                    None => self.set_status("Stopped audition"),
                }
                Ok(out)
            }
            AuditionPlan::Score {
                node,
                rack,
                length,
                toggle,
            } => {
                if toggle
                    && self
                        .playback
                        .performance()
                        .audition
                        .is_some_and(|a| (a.node, a.rack) == (node, rack))
                {
                    return self.stop_audition();
                }
                let audition = self
                    .playback
                    .audition_node(node, rack, length, &self.assets)?;
                self.assets.cancel_sample_audition();
                let length = audition.length;
                let mut out = if audition.solo {
                    self.set_status(format!("AUDITION (SOLO) · {length} steps"));
                    let mut out = self.hardware.release_held();
                    out.transport.push(TransportIntent::Seek { step: 0 });
                    out.transport.push(TransportIntent::Play { playing: true });
                    out
                } else {
                    self.set_status(format!(
                        "AUDITION (LIVE) · {length} steps · joins at {}",
                        self.playback.transport_step_position_label(audition.anchor)
                    ));
                    Outcome::default()
                };
                out.changed = true;
                out.audition = Some(AuditionCommand::Stop);
                Ok(out)
            }
        }
    }

    fn stop_audition(&mut self) -> Result<Outcome> {
        let (out, message) = self.stop_audition_with_message()?;
        if let Some(message) = message {
            self.set_status(message);
        }
        Ok(out)
    }

    fn stop_audition_with_message(&mut self) -> Result<(Outcome, Option<&'static str>)> {
        use playback::AuditionStop;
        let stopped = self.playback.stop_audition()?;
        self.assets.cancel_sample_audition();
        let Some(stopped) = stopped else {
            return Ok((Outcome::default(), None));
        };
        let (mut out, message) = match stopped {
            AuditionStop::Preview => (Outcome::default(), Some("Stopped audition")),
            AuditionStop::Layer | AuditionStop::Solo(_) => {
                let mut out = self.hardware.release_held();
                let message = if let AuditionStop::Solo(step) = stopped {
                    out.transport.push(TransportIntent::Play { playing: false });
                    out.transport.push(TransportIntent::Seek { step });
                    "Stopped audition · returned to song"
                } else {
                    "Stopped audition · live playback continues"
                };
                out.changed = true;
                (out, Some(message))
            }
        };
        out.audition = Some(AuditionCommand::Stop);
        Ok((out, message))
    }

    fn end_audition_after_commit(&mut self, out: &mut Outcome) {
        if !self.playback.is_any_auditioning() {
            return;
        }
        match self.stop_audition_with_message() {
            Ok((stopped, _)) => out.merge(stopped),
            Err(error) => self
                .feedback
                .append(&format!(" · could not stop audition · {error:#}")),
        }
    }

    /// An edit is already durable here. Failure to exit an audition cannot
    /// make a successful edit appear safe to submit a second time.
    fn reconcile_audition(&mut self, out: &mut Outcome) {
        let Some(audition) = self.playback.performance().audition else {
            return;
        };
        let project = self.document().project();
        let node_ok = project
            .node_type(audition.node)
            .is_ok_and(|t| t == NodeType::Notes);
        let rack_ok = if project.voice_rack(audition.rack).is_some() {
            self.assets
                .rack_samples_ready(project, audition.rack)
                .is_ok()
        } else {
            audition.rack == AUDITION_RACK_ID
        };
        if !node_ok || !rack_ok {
            match self.stop_audition() {
                Ok(stopped) => {
                    out.merge(stopped);
                    self.set_status("Edit applied · audition ended");
                }
                Err(error) => self.set_status(format!(
                    "Edit applied · could not stop audition · {error:#}"
                )),
            }
        }
    }

    /// Restore the host's autosave without granting authority to overwrite the launch path.
    fn recover(
        &mut self,
        checkpoint: &Path,
        project: Project,
        flags: LiveFlags,
    ) -> Result<Outcome> {
        let project = self
            .durable_document()
            .remap_recovery(project, checkpoint)?;
        let previous =
            self.playback
                .recover(project, flags, self.hardware.capture().recording())?;
        self.assets.cancel_sample_selection();
        self.sync_loaded_samples();
        self.editor
            .accept_recovery(&self.playback, &self.assets, &previous);
        self.set_status("Recovered unsaved changes · Save to keep or undo to revert");
        Ok(Outcome {
            changed: true,
            samples_changed: true,
            ..self.hardware.release_held()
        })
    }

    pub fn shutdown(&mut self) -> Outcome {
        if let Err(error) = self
            .playback
            .finish_take_for_exit(self.hardware.capture().recording(), self.io.as_ref())
        {
            self.set_status(format!("Take save error on exit: {error:#}"));
        }
        let mut out = self.hardware.release_all_notes();
        self.playback.pause_transport();
        out.merge(self.stop_preview());
        out.transport.push(TransportIntent::Reset { step: 0 });
        out
    }

    fn confirm(&mut self, verb: ConfirmVerb) -> Result<Outcome> {
        let durable =
            DurableDocument::new(self.playback.document(), &self.assets, self.io.as_ref());
        let decision = self.editor.confirm(verb, &durable, self.playback.takes())?;
        match decision {
            Some(decision) => self.accept_confirmation(decision),
            None => Ok(Outcome::default()),
        }
    }

    fn accept_confirmation(&mut self, decision: confirmation::Decision) -> Result<Outcome> {
        use confirmation::Decision;
        match decision {
            Decision::Cancel => {
                self.set_status("Cancelled");
                Ok(self.hardware.release_held())
            }
            Decision::Save(after) => {
                self.save_document(document::SaveRequest::Current(Some(after)))
            }
            Decision::Session(op) => self.execute_session(op),
            Decision::Author(op) => self.execute_authored(op),
            Decision::Quit => {
                self.playback
                    .finish_take_for_exit(self.hardware.capture().recording(), self.io.as_ref())?;
                Ok(Outcome {
                    quit: true,
                    discard_recovery: true,
                    ..Outcome::default()
                })
            }
            Decision::ReplaceProject(approval) => {
                self.save_document(document::SaveRequest::Approved(approval))
            }
            Decision::ReplaceAsset(plan) => self.save_asset(dispatch::AssetSave::Replace(plan)),
            Decision::ReplaceGrooves(plan) => {
                let out = self.publish_groove(document::GrooveRequest::Replace(plan))?;
                self.editor.finish_value(&Ok(Outcome::default()));
                Ok(out)
            }
            Decision::Take(plan, disposition) => {
                self.change_take(perform::TakeRequest::Approved(plan, disposition))
            }
            Decision::Retry(ticket) => self.retry_recording(&ticket),
            Decision::DiscardRecording(approval) => {
                self.recording_input().discard(approval)?;
                self.set_status("Discarded unsaved audio recording");
                Ok(Outcome::default())
            }
            Decision::MidiMappings(plan) => {
                let update = self.hardware.approve_mappings(self.io.as_ref(), plan)?;
                Ok(self.device_outcome(update))
            }
        }
    }

    pub fn recording(&self) -> &RecordingState {
        self.hardware.capture().recording()
    }

    pub fn recording_input(&mut self) -> RecordingInput<'_> {
        self.hardware.recording_input()
    }

    pub fn disarm_recording(&mut self, request: &Arc<RecordingRequest>) {
        if self.recording_input().disarm(request) {
            self.set_status("Recording stopped before input began");
        }
    }

    /// Rejecting an arm must only pause a transport started by that arm.
    pub fn reject_recording_arm(&mut self, request: &Arc<RecordingRequest>, message: String) {
        if self.recording_input().disarm(request) {
            if request.starts_transport() {
                self.playback.pause_transport();
            }
            self.report_recording_error(message);
        }
    }

    pub fn reject_capture(&mut self, request: &Arc<RecordingRequest>, message: String) {
        if self.recording_input().disarm(request) {
            self.report_recording_error(message);
        }
    }

    fn report_recording_error(&mut self, message: String) {
        if self.recording_input().fail(message) {
            self.feedback.clear();
        }
    }

    fn offer_recording_recovery(&mut self) -> bool {
        let Some(ticket) = self.recording().pending_write() else {
            return false;
        };
        self.editor
            .open_confirm_overlay(ConfirmAction::RecoverRecording(ticket));
        true
    }

    fn retry_recording(&mut self, ticket: &RecordingWrite) -> Result<Outcome> {
        let document =
            DurableDocument::new(self.playback.document(), &self.assets, self.io.as_ref());
        let retry = self.hardware.recording_input().retry(ticket, &document)?;
        self.editor.dismiss_recording_recovery(ticket);
        self.set_status("Saving retained recording…");
        Ok(Outcome {
            recording_write: Some(retry),
            ..Outcome::default()
        })
    }

    pub fn recording_for_exit(&mut self) -> Result<Option<RecordingWrite>> {
        let Some(ticket) = self.recording().pending_write() else {
            return Ok(None);
        };
        if self.recording().recovery_notice().is_some() {
            return Ok(self.retry_recording(&ticket)?.recording_write);
        }
        Ok(Some(ticket))
    }

    pub fn publish_recording(
        &mut self,
        ticket: &RecordingWrite,
        write: impl FnOnce(&CapturedAudio, &Path) -> Result<cadence_core::sampler::RecordedWavStats>,
    ) -> Result<Outcome> {
        let document =
            DurableDocument::new(self.playback.document(), &self.assets, self.io.as_ref());
        let landing = match self
            .hardware
            .recording_input()
            .publish(ticket, &document, write)
        {
            Ok(landing) => landing,
            Err(error) => {
                if self.recording().pending_write().as_ref() == Some(ticket) {
                    self.feedback.clear();
                    self.offer_recording_recovery();
                }
                return Err(error);
            }
        };
        let path = landing.output_path.clone();
        let result = self
            .durable_document()
            .plan_landing(landing)
            .and_then(|edit| self.publish(edit))
            .with_context(|| format!("WAV saved at {}", path.display()));
        if let Err(error) = &result {
            self.report_recording_error(format!("{error:#}"));
        }
        result
    }

    fn toggle_recording(&mut self) -> Result<Outcome> {
        if self.recording().is_active() || self.recording().needs_recovery() {
            return self.stop_recording();
        }
        if self.config().audio_input_device.is_none() {
            self.set_status(recording::INPUT_REQUIRED);
            return Ok(Outcome::default());
        }
        self.start_recording(StartRecordingOpts::default())
    }

    fn start_recording(&mut self, options: StartRecordingOpts) -> Result<Outcome> {
        let plan = options.prepare(
            &self.playback,
            self.editor.workspace(),
            &self.durable_document(),
            self.config(),
        )?;
        let arm = self.hardware.reserve_capture()?;
        let mut out = if let Some(cue) = &plan.cue {
            self.playback
                .cue(cue.step, true, cue.region, self.io.as_ref())?
                .0
        } else {
            Outcome::default()
        };
        let label = plan.request.status(&self.playback);
        out.recording_command = Some(arm.commit(plan.request));
        if plan.cue.is_some() {
            out.merge(self.hardware.release_held());
        }
        self.feedback.show(label);
        Ok(out)
    }

    fn stop_recording(&mut self) -> Result<Outcome> {
        if let Some(ticket) = self.recording().pending_write() {
            return self.retry_recording(&ticket);
        }
        let (out, label) = self.hardware.finish_recording(false);
        self.set_status(label);
        Ok(out)
    }

    fn cancel_recording(&mut self) -> Outcome {
        if self.offer_recording_recovery() {
            return Outcome::default();
        }
        let (out, label) = self.hardware.finish_recording(true);
        self.set_status(label);
        out
    }

    fn arm_take(&mut self, intent: SwitchIntent) -> Result<Outcome> {
        let message = self.playback.arm_take(intent, self.io.as_ref())?;
        self.feedback.show(message);
        Ok(Outcome::default())
    }

    fn save_take(&mut self, destination: TakeDestination) -> Result<Outcome> {
        let message = self.playback.publish_take(destination, self.io.as_ref())?;
        self.feedback.show(message);
        Ok(Outcome::default())
    }

    fn change_take(&mut self, request: perform::TakeRequest) -> Result<Outcome> {
        use perform::TakeChange;
        match self.playback.change_take(request, self.io.as_ref())? {
            TakeChange::Confirm(pending) => {
                self.set_status(pending.prompt());
                self.editor
                    .open_confirm_overlay(ConfirmAction::Take(Arc::new(pending)));
            }
            TakeChange::Discarded(message) => self.feedback.show(message),
            TakeChange::Loaded(message) => {
                self.editor.finish_take_load();
                match self.visit(Visit::Take) {
                    Ok(_) => self.feedback.show(message),
                    Err(error) => self
                        .feedback
                        .show(format!("{message} · could not open Take · {error:#}")),
                }
            }
        }
        Ok(Outcome::default())
    }

    fn save_document(&mut self, request: document::SaveRequest) -> Result<Outcome> {
        use document::{AfterSave, SavePlan};
        match self.document().save_plan(self.io.as_ref(), request)? {
            SavePlan::Copy(write) => write.copy_to(&self.durable_document(), self.recording())?,
            SavePlan::Choose(after) => {
                let (hub, label) = match after {
                    Some(action) => (
                        file_hub::FileHubState::project_save(&self.file_defaults(), action),
                        "Choose a save path before continuing".to_owned(),
                    ),
                    None => FileHubTarget::Tab(FileHubTab::Save).prepare(&self.file_defaults()),
                };
                self.editor.open_file_hub(hub);
                self.feedback.show(label);
            }
            SavePlan::Confirm(pending) => {
                self.editor
                    .open_confirm_overlay(ConfirmAction::ReplaceProject(
                        Arc::new(pending),
                        self.durable_document().stamp(),
                    ));
            }
            SavePlan::Write(write, after) => {
                let mut out = self.with_authored_song(|app| app.publish_project(write))?;
                let next = match after {
                    AfterSave::Hub => self.editor.complete_project_save(),
                    AfterSave::Direct(after) => after,
                };
                if let Some(approved) = next {
                    let decision = approved.resume(&self.durable_document());
                    match decision.and_then(|continuation| self.accept_confirmation(continuation)) {
                        Ok(next) => out.merge(next),
                        Err(error) => self
                            .feedback
                            .append(&format!(" · Could not continue: {error:#}")),
                    }
                }
                return Ok(out);
            }
        }
        Ok(Outcome::default())
    }

    fn publish_project(&mut self, write: document::ProjectWrite) -> Result<Outcome> {
        let samples_changed = self.playback.write_project(
            write,
            &mut self.assets,
            self.hardware.capture().recording(),
            self.hardware.config(),
            self.io.as_ref(),
        )?;
        let path = self.playback.document().save_path();
        self.feedback.show(format!("Saved {}", path.display()));
        if let Err(error) = self.hardware.record_recent_project(self.io.as_ref(), path) {
            self.feedback.prepend_warning(format!("{error:#}"));
        }
        Ok(Outcome {
            samples_changed,
            ..Outcome::default()
        })
    }

    fn open_source(&mut self, source: SessionSource) -> Result<Outcome> {
        let song = source.prepare(self.io.as_ref(), self.config(), self.assets.preset_search())?;
        let out =
            self.replace_document(song.project, song.flags, song.catalogs, song.destination)?;
        if let Some(status) = song.status {
            self.set_status(status);
            self.surface_groove_warnings();
        }
        if let Some(path) = song.original {
            if let Err(error) = self.hardware.record_recent_project(self.io.as_ref(), &path) {
                self.feedback.prepend_warning(format!("{error:#}"));
            }
        }
        Ok(out)
    }

    fn apply_new(&mut self, title: Option<String>) -> Result<Outcome> {
        let mut project = Project::empty_with_config(self.config());
        if let Some(title) = title {
            project.title = cadence_core::domain::SongName::new(title, "Project")?;
        }
        let untitled_path = self.document().asset_base().join("untitled.json");
        self.replace_document(
            project,
            LiveFlags::default(),
            self.assets.preset_search().discover(
                self.io.as_ref(),
                &untitled_path,
                self.document().asset_base(),
                self.config(),
                None,
            ),
            DocumentPath::Suggested(untitled_path),
        )
    }

    pub fn check_revision(&self, expected_revision: Option<u64>) -> Result<()> {
        if let Some(revision) = expected_revision {
            ensure!(
                revision == self.document().revision(),
                "Revision conflict: expected {revision}, current {}",
                self.document().revision()
            );
        }
        Ok(())
    }
    pub fn durable_document(&self) -> DurableDocument<'_> {
        DurableDocument::new(self.playback.document(), &self.assets, self.io.as_ref())
    }

    fn change_groove_bank(&mut self, path: Option<&Path>) -> Result<Outcome> {
        let project_bank = self.document().authored_project().groove_bank.as_ref();
        let bank = self
            .assets
            .prepare_grooves(self.io.as_ref(), path, project_bank)?;
        let mut outcome = self.cancel_active_preview_browser()?;
        let message = self.playback.activate_grooves(&mut self.assets, bank);
        self.feedback.show(message);
        outcome.changed = true;
        Ok(outcome)
    }

    fn reload_presets(&mut self) -> Result<Outcome> {
        self.assets.reload_presets(
            self.io.as_ref(),
            self.playback.document(),
            self.hardware.config(),
        );
        let presets = self.assets.presets();
        let total = presets.entries().len();
        let mut outcome = if self.editor.reconcile_presets(presets) {
            self.preview_browser_selection()?
        } else {
            Outcome::default()
        };
        outcome.changed = true;
        self.set_status(format!(
            "Reloaded {total} Rack preset{}",
            if total == 1 { "" } else { "s" }
        ));
        Ok(outcome)
    }

    fn browse_samples(&mut self, target: BrowserTarget) -> Result<Outcome> {
        let preferred = target
            .preferred(self.document().authored_project(), self.editor.overlays())?
            .and_then(|locator| self.assets.resolve_sample_path(self.io.as_ref(), locator));
        self.with_authored_song(|app| {
            app.assets
                .request_sample(&app.io, SampleRequest::Open(preferred))?;
            app.editor
                .start_sample_search(app.playback.document(), target);
            let mut out = app.hardware.release_held();
            out.merge(app.audition(AuditionRequest::EndPreview)?);
            app.feedback.show("Sample Browser".into());
            Ok(out)
        })
    }

    pub fn browser_busy(&self) -> bool {
        self.editor.overlays().browser().is_some() && self.assets.sample_loading()
    }

    pub fn browser_accept_pending(&self) -> bool {
        self.editor.overlays().browser().is_some()
            && self.assets.pending_sample_action() == Some(SampleIntent::Accept)
    }

    /// The host only drains a decoder completion. A deferred acceptance is
    /// delivered as the same command as a fresh activation of the Load button.
    pub fn poll_browser_updates(&mut self) -> Result<Outcome> {
        if self
            .editor
            .overlays()
            .browser()
            .is_none_or(|browser| browser.target(self.document()).is_err())
        {
            self.assets.cancel_sample_selection();
            return Ok(Outcome::default());
        }
        match self.assets.poll_sample(&self.io) {
            Some(SampleIntent::Accept) => self.browser(BrowserAction::Load),
            Some(SampleIntent::Audition) => self.browser(BrowserAction::Audition),
            None => Ok(Outcome::default()),
        }
    }

    fn close_browser(&mut self) -> Result<Outcome> {
        self.assets.cancel_sample_selection();
        self.editor
            .end_sample_search(self.playback.document(), false);
        let out = self.audition(AuditionRequest::EndPreview)?;
        self.set_status("Sample browsing cancelled · rack unchanged");
        Ok(out)
    }

    fn sample_intent(&mut self, intent: SampleIntent) -> Result<Outcome> {
        let Some(browser) = self.editor.overlays().browser() else {
            return Ok(Outcome::default());
        };
        let Ok(target) = browser.target(self.document()) else {
            let out = self.close_browser()?;
            self.set_status("Project changed during sample selection. Reopen the browser to load.");
            return Ok(out);
        };
        if self.assets.defer_sample_action(intent) {
            return Ok(Outcome::default());
        }
        let result = match intent {
            SampleIntent::Audition => self
                .assets
                .browser_audition()
                .and_then(|request| self.audition(request)),
            SampleIntent::Accept => self.load_chosen_sample(target),
        };
        match result {
            Ok(outcome) => Ok(outcome),
            Err(error) if self.editor.overlays().browser().is_some() => {
                self.editor
                    .sample_selection_result(Some(format!("{error:#}")));
                Ok(Outcome::default())
            }
            Err(error) => Err(error),
        }
    }

    fn finish_sample_load(&mut self, edit: document::SongEdit) -> Result<Outcome> {
        let mut out = self.publish(edit)?;
        // The same locator may now refer to newly decoded bytes.
        if !out.samples_changed {
            self.sync_loaded_samples();
            out.samples_changed = true;
        }
        self.editor
            .end_sample_search(self.playback.document(), true);
        Ok(out)
    }

    fn load_chosen_sample(&mut self, target: BrowserTarget) -> Result<Outcome> {
        let chosen = self.assets.chosen_sample(self.io.as_ref())?;
        let mut out = match target {
            BrowserTarget::Workflow | BrowserTarget::NewSampler => {
                let outcome = self.editor.draft_sample(
                    &self.playback,
                    &self.assets,
                    chosen.locator,
                    chosen.name,
                    matches!(target, BrowserTarget::NewSampler),
                )?;
                self.execute_sheet_outcome(outcome)?
            }
            BrowserTarget::AssignModule {
                rack,
                zone_id,
                module_id,
            } => {
                let edit = self
                    .document()
                    .assign_browser_sample(rack, zone_id, module_id, chosen)?;
                self.finish_sample_load(edit)?
            }
            BrowserTarget::AddZone { rack } => {
                let edit = self.document().add_sample_zone(rack, chosen)?;
                self.finish_sample_load(edit)?
            }
        };
        self.assets.cancel_sample_selection();
        out.merge(self.audition(AuditionRequest::EndPreview)?);
        Ok(out)
    }

    fn browse_presets(&mut self, target: Option<Id>) -> Result<Outcome> {
        let Some(rack) = target else {
            self.set_status("Select a Voice Rack before browsing presets");
            return Ok(Outcome::default());
        };
        let mut out = self.cancel_active_preview_browser()?;
        let label = self
            .editor
            .open_preset_trial(self.playback.document(), &self.assets, rack)?;
        out.merge(self.preview_browser_selection()?);
        self.feedback.show(label);
        Ok(out)
    }

    fn browse_grooves(&mut self, target: Option<Id>) -> Result<Outcome> {
        let Some(device) = target else {
            self.set_status("Select a Filter effect first");
            return Ok(Outcome::default());
        };
        let mut out = self.cancel_active_preview_browser()?;
        self.visit(Visit::Effect(device))?;
        let label =
            self.editor
                .open_groove_trial(self.playback.document(), &self.assets, device)?;
        out.merge(self.preview_browser_selection()?);
        self.feedback.show(label);
        Ok(out)
    }

    fn show_groove_export(&mut self, device: Id) -> Result<Outcome> {
        let prompt = self.durable_document().prepare_groove_export(device)?;
        let value = self.fields().begin_save_filter_groove_input(
            prompt.save,
            prompt.current,
            prompt.initial,
        )?;
        Ok(self.present_prompt(value))
    }

    fn publish_groove(&mut self, request: document::GrooveRequest) -> Result<Outcome> {
        let owner = self
            .editor
            .overlays()
            .value_input()
            .and_then(value_editor::ValueInput::groove_save)
            .context("Reopen Save Filter Groove.")?;
        match self.durable_document().publish_groove(owner, request)? {
            document::GrooveResult::Confirm(plan) => self
                .editor
                .open_confirm_overlay(ConfirmAction::ReplaceGrooveBank(plan)),
            document::GrooveResult::Published(message) => self.feedback.show(message),
        }
        Ok(Outcome::default())
    }

    fn preview_browser_selection(&mut self) -> Result<Outcome> {
        let Some(trial) = self.editor.browser_trial(self.playback.document())? else {
            return Ok(Outcome::default());
        };
        let original = trial.edit.is_none();
        let rack = trial.checkpoint.map(|at| at.rack());
        match self
            .playback
            .audition_trial(trial.edit, rack, &mut self.assets, self.io.as_ref())
        {
            Ok(outcome) => {
                if let Some(name) = &trial.name {
                    self.feedback.show(format!("Previewing '{name}'"));
                }
                self.editor.accept_trial(
                    self.playback.document().project(),
                    trial.checkpoint,
                    original,
                    trial.name,
                );
                Ok(outcome)
            }
            Err(error) => {
                self.feedback
                    .show(format!("Preview unavailable: {error:#}"));
                self.editor.reject_trial(format!("{error:#}"));
                Ok(Outcome::default())
            }
        }
    }

    fn suspend_preview(&mut self) -> Result<Option<SuspendedPreview>> {
        let Some(mut browser) = self.editor.suspend_preview(self.playback.document())? else {
            return Ok(None);
        };
        let audio = match self
            .playback
            .suspend_preview(browser.rack(), &mut self.assets)
        {
            Ok(audio) => audio,
            Err(error) => {
                browser.restore(&mut self.editor);
                return Err(error);
            }
        };
        let feedback = self.feedback.suspend();
        self.feedback.show(browser.take_message());
        Ok(Some(SuspendedPreview {
            browser,
            audio,
            feedback,
        }))
    }

    fn cancel_active_preview_browser(&mut self) -> Result<Outcome> {
        let mut outcome = Outcome::default();
        if let Some(preview) = self.suspend_preview()? {
            preview.audio.accept(&mut outcome);
        }
        Ok(outcome)
    }

    /// Run an authored-song mutation after suspending any active browser preview trial.
    /// A rejected transition restores the trial while the browser and authored revision stay intact.
    fn with_authored_song(
        &mut self,
        run: impl FnOnce(&mut Self) -> Result<Outcome>,
    ) -> Result<Outcome> {
        let preview = self.suspend_preview()?;
        let result = run(self);
        let Some(preview) = preview else {
            return result;
        };
        match result {
            Ok(mut outcome) => {
                preview.audio.accept(&mut outcome);
                Ok(outcome)
            }
            Err(error) => {
                if !self.editor.overlays().is_preview_browser()
                    && preview.audio.restore(&mut self.playback, &mut self.assets)
                {
                    self.feedback.restore(preview.feedback);
                    preview.browser.restore(&mut self.editor);
                }
                Err(error)
            }
        }
    }

    fn execute_view(&mut self, op: ViewOp) -> Result<Outcome> {
        match op {
            ViewOp::Workspace(operation) => self.reframe(operation),
            ViewOp::Viewport(operation) => self.execute_viewport_pointer(operation),
            ViewOp::Cursor(cursor) => {
                self.move_cursor(cursor);
                Ok(Outcome::default())
            }
            ViewOp::SetArrangeView { view } => {
                self.editor.show_score(self.playback.document(), view)?;
                self.set_status(format!("Score · {}", view.label()));
                Ok(Outcome::default())
            }
            ViewOp::SelectArrangementEvent { event } => {
                let label = self.editor.select_event(self.playback.document(), event)?;
                self.finish_selection(workspace::CursorEffect::LeaveFollow);
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            ViewOp::InspectArrangementEvent { event } => {
                self.editor.inspect_event(self.playback.document(), event)
            }
            ViewOp::SelectNode { node } => self.visit(Visit::Node(node)),
            ViewOp::SelectLane { lane } => self.visit(Visit::LaneRack(lane)),
            ViewOp::SelectPlacement { placement } => {
                self.visit(Visit::Placement(PlacementVisit::Named(placement)))
            }
            ViewOp::SelectRack { rack } => self.visit(Visit::Rack(rack)),
            ViewOp::SelectEffect { device } => self.visit(Visit::Effect(device)),
            ViewOp::OpenLocalScope { placement } => self.visit(Visit::LocalScope(placement)),
            ViewOp::ZoneSelect { rack, zone } => {
                let rack = self.voice_target(rack)?;
                let project = self.playback.document().authored_project();
                let idx = project
                    .voice_patch(rack)
                    .and_then(|voice| voice.find_zone(&zone))
                    .with_context(|| format!("Zone '{zone}' not found"))?;
                self.feedback.show(self.editor.choose_zone(
                    project,
                    rack,
                    workspace::ZoneChoice::Index(idx),
                )?);
                Ok(Outcome::default())
            }
            ViewOp::ZoneStep { rack, delta } => {
                let rack = self.voice_target(rack)?;
                self.feedback.show(self.editor.choose_zone(
                    self.playback.document().authored_project(),
                    rack,
                    workspace::ZoneChoice::Step(delta),
                )?);
                Ok(Outcome::default())
            }
        }
    }

    fn execute_live(&mut self, op: LiveOp) -> Result<Outcome> {
        match op {
            LiveOp::Play { playing } => self.play(playing),
            LiveOp::Stop => self.stop(),
            LiveOp::StopAudition => self.stop_audition(),
            LiveOp::AudioPanic => self.apply_audio_panic(),
            LiveOp::Advance { steps } => Ok(self.advance(steps)),
            LiveOp::CueSelection { play } => {
                self.cue(self.editor.workspace().arrange().step as usize, play, None)
            }
            LiveOp::CueSong { step, play } => self.cue(step, play, None),
            LiveOp::CueBar { bar } => self.cue_bar(bar),
            LiveOp::Follow(intent) => Ok(self.change_follow(intent)),
            LiveOp::Mix {
                target,
                flag,
                intent,
            } => {
                let update = match target {
                    LiveMixTarget::Lane(id) => self.playback.switch_lane(id, flag, intent)?,
                    LiveMixTarget::Rack(rack) => self.playback.switch_rack(rack, flag, intent)?,
                };
                Ok(self.report_live(update))
            }
            LiveOp::ClearMeters { rack } => {
                self.set_status(match rack {
                    Some(r) => format!(
                        "Cleared peak/clip hold on {}",
                        self.document()
                            .project()
                            .rack_name(r)
                            .context("Rack missing")?
                    ),
                    None => "Cleared all peak/clip holds".into(),
                });
                Ok(Outcome {
                    clear_mixer_meters: Some(rack),
                    ..Outcome::default()
                })
            }
            LiveOp::Loop(change) => self.change_loop(change),
            LiveOp::RestartLoop => self.restart_loop(),
            LiveOp::JumpSection { section, at } => self.jump_section(section, at),
            LiveOp::Launch { lane, entry, at } => self
                .playback
                .gate(lane, Some(entry), at)
                .map(|update| self.report_live(update)),
            LiveOp::Release { lane, at } => self
                .playback
                .gate(lane, None, at)
                .map(|update| self.report_live(update)),
            LiveOp::ReleaseAll { at } => self
                .playback
                .release_all(at)
                .map(|update| self.report_live(update)),
            LiveOp::ToggleLane { lane, at } => self
                .playback
                .toggle_lane(lane, at)
                .map(|update| self.report_live(update)),
            LiveOp::CancelPending { all } => self
                .playback
                .cancel_pending(all)
                .map(|update| self.report_live(update)),
            LiveOp::Stage => {
                let message = self.playback.start_stage()?;
                self.set_status(message);
                Ok(Outcome::default())
            }
            LiveOp::FinishStaging { choice } => {
                let update = self
                    .playback
                    .finish_stage(choice, self.editor.workspace().arrange().step)?;
                self.editor.close_stage_review();
                Ok(self.report_live(update))
            }
            LiveOp::Audition { node, length } => {
                self.audition(AuditionRequest::Node { node, length })
            }
            LiveOp::LiveValue { target, value } => {
                let change = self.parameters().live_change(target, value)?;
                self.apply_parameter(change)
            }
            LiveOp::ReleaseLiveValues => {
                let change = self.parameters().release_all();
                self.apply_parameter(change)
            }
            LiveOp::ArmFromHere => {
                self.playback.arm_from_here();
                Ok(Outcome::default())
            }
            LiveOp::TakeArmed(intent) => self.arm_take(intent),
            LiveOp::Take(gesture) => {
                self.feedback.navigated(self.playback.take_cursor(gesture));
                Ok(Outcome::default())
            }
        }
    }

    fn execute_authored(&mut self, op: SongOp) -> Result<Outcome> {
        if matches!(op, SongOp::History(HistoryStep::Undo)) {
            if let Some(message) = self.playback.unstage() {
                self.feedback.show(message);
                return Ok(Outcome::default());
            }
        }
        self.execute_song_op(op)
    }

    fn execute_song_op(&mut self, op: SongOp) -> Result<Outcome> {
        match op {
            SongOp::Material(edit) => {
                let plan = edit.plan(self.document())?;
                self.publish_optional(plan)
            }
            SongOp::Score(edit) => {
                let decision = match edit {
                    ScoreEdit::PlacedLane {
                        name,
                        sound: PlacedSound::New(choice),
                        length_steps,
                        events,
                        start_step,
                        duration_steps,
                        phase,
                        voice,
                    } => {
                        let voice_patch = self.assets.materialize_sound_choice(
                            self.io.as_ref(),
                            &choice,
                            false,
                        )?;
                        EditDecision::Write(self.document().apply_placed_lane(
                            dispatch::material::PlacedLaneSpec {
                                name,
                                sound: dispatch::material::LaneSound::Voice(voice_patch),
                                length_steps,
                                events,
                                start_step,
                                duration_steps,
                                phase,
                                voice,
                            },
                        )?)
                    }
                    other => self.score_planner().plan_edit(other)?,
                };
                self.apply_edit_decision(decision)
            }
            SongOp::Rack(op) => self.execute_rack_op(op),
            SongOp::Sample(op) => {
                let plan = self
                    .durable_document()
                    .plan_sample_op(self.editor.workspace(), op)?;
                self.publish(plan)
            }
            SongOp::Param(op) => {
                let plan = self.authored_parameters().plan_param_op(
                    op,
                    &self.playback,
                    self.editor.workspace().arrange(),
                    self.editor.input().drag(),
                )?;
                match plan {
                    ParamPlan::Change(change) => self.apply_parameter(change),
                    ParamPlan::Decision(decision) => self.apply_edit_decision(decision),
                }
            }
            SongOp::History(step) => self.change_history(step),
        }
    }

    fn execute_rack_op(&mut self, op: RackOp) -> Result<Outcome> {
        use dispatch::mixer::RackPlan;
        match op.plan(self.document(), self.assets.filter_grooves().len())? {
            RackPlan::Edit(edit) => self.publish_optional(edit),
            RackPlan::DisconnectCable(edit) => {
                let outcome = self.publish(edit)?;
                if let Some(undo) = self.commands().shortcut_hint(StudioCommand::Undo) {
                    self.feedback.append(&format!(" · {undo} undoes"));
                }
                Ok(outcome)
            }
            RackPlan::Bypass(target, intent) => self.change_bypass(target, intent),
            RackPlan::CreateRack { name, role, sound } => self.create_rack(name, role, sound),
            RackPlan::LoadPreset { rack, preset } => self.load_preset(rack, &preset),
            RackPlan::InstallPreset { rack, preset } => self.install_preset(rack, *preset),
            RackPlan::ZoneEdit { rack, change } => self.edit_zone(rack, None, change),
            RackPlan::ZoneAddition { rack, addition } => self.add_zone(rack, addition),
        }
    }

    fn execute_hardware(&mut self, op: HardwareOp) -> Result<Outcome> {
        match op {
            HardwareOp::Midi(event) => self.midi_input(event),
            HardwareOp::RestartAudio => self.apply_restart_audio(),
            HardwareOp::RescanAudio => self.apply_rescan_audio(),
            HardwareOp::ConfigureAudioInput {
                device,
                mode,
                latency_ms,
                monitor,
            } => {
                use preferences::InputEdit;
                let device_edit = match device {
                    AudioInputDeviceChoice::Unchanged => None,
                    AudioInputDeviceChoice::Disabled => Some(InputEdit::Device(None)),
                    AudioInputDeviceChoice::Named(name) => Some(InputEdit::Device(Some(name))),
                };
                let edits = [
                    device_edit,
                    mode.map(InputEdit::Mode),
                    latency_ms.map(InputEdit::Latency),
                    monitor.map(InputEdit::Monitor),
                ]
                .into_iter()
                .flatten()
                .collect();
                self.request_device(devices::DeviceChoice::Input(edits))
            }
            HardwareOp::CycleInputMonitor => self.request_device(
                preferences::InputEdit::Monitor(self.config().audio_input_monitor.cycle(1)).into(),
            ),
            HardwareOp::SetMidiProfile { profile } => {
                self.request_device(devices::DeviceChoice::Profile(profile))
            }
            HardwareOp::SetMidiPadMode { mode } => {
                self.request_device(devices::DeviceChoice::PadMode(mode))
            }
            HardwareOp::SetMidiPickup { enabled } => {
                self.request_device(devices::DeviceChoice::Pickup(enabled))
            }
            HardwareOp::ToggleAudioRecord => self.toggle_recording(),
            HardwareOp::StartAudioRecord(opts) => self.start_recording(opts),
            HardwareOp::StopAudioRecord => self.stop_recording(),
            HardwareOp::CancelAudioRecord => Ok(self.cancel_recording()),
        }
    }

    fn execute_session(&mut self, op: SessionOp) -> Result<Outcome> {
        match op {
            SessionOp::New { title } => self.apply_new(title),
            SessionOp::Open { path } => self.open_source(SessionSource::Open(path)),
            SessionOp::ImportExternal { path } => self.open_source(SessionSource::Import(path)),
            SessionOp::Save { path } => self.save_document(document::SaveRequest::Explicit(path)),
            SessionOp::WriteProjectCopy(path) => {
                self.save_document(document::SaveRequest::Copy(path))
            }
            SessionOp::Recover {
                checkpoint,
                project,
                flags,
            } => self.recover(&checkpoint, *project, flags),
            SessionOp::SaveBundle { dir } => Ok(Outcome {
                bundle: Some(self.save_bundle(&dir)?),
                ..Outcome::default()
            }),
            SessionOp::SavePreset { rack, path } => {
                self.save_asset(dispatch::AssetSave::ExplicitPreset { rack, path })
            }
            SessionOp::Export { path, bars } => {
                self.request_export(file_hub::export::Export::explicit(
                    path,
                    bars,
                    self.hardware.effective_audio_sample_rate(0),
                ))
            }
            SessionOp::Bounce {
                scope,
                name,
                create_lane,
                target,
            } => {
                let plan = bounce::BouncePlan {
                    scope,
                    name,
                    create_lane,
                    target,
                };
                let request = self.durable_document().prepare_bounce(
                    plan,
                    &self.playback,
                    self.editor.workspace(),
                    self.hardware.effective_audio_sample_rate(0),
                )?;
                self.feedback.show(request.message());
                Ok(Outcome {
                    bounce: Some(request),
                    ..Outcome::default()
                })
            }
            SessionOp::LoadTake { path } => self.change_take(perform::TakeRequest::Load(path)),
            SessionOp::SaveTake { path } => {
                let destination = match path {
                    Some(path) => TakeDestination::Explicit(ExplicitTake(path)),
                    None => TakeDestination::Proposed(TakeDestination::suggested_path(
                        self.document(),
                        self.io.as_ref(),
                    )?),
                };
                self.save_take(destination)
            }
            SessionOp::DiscardTake => self.change_take(perform::TakeRequest::Discard),
            SessionOp::ReloadSamples => self.apply_reload_samples(),
            SessionOp::ReloadPresets => self.reload_presets(),
            SessionOp::LoadGrooveBank { path } => self.change_groove_bank(Some(&path)),
            SessionOp::ReloadGrooveBank => self.change_groove_bank(None),
            SessionOp::SupplyPresets(presets) => {
                self.assets.supply_presets(presets);
                if self.editor.reconcile_presets(self.assets.presets()) {
                    self.preview_browser_selection()
                } else {
                    Ok(Outcome::default())
                }
            }
            SessionOp::WriteSampleRiffMetadata { rack, zone, module } => {
                let mut out = self.cancel_active_preview_browser()?;
                let message = self
                    .durable_document()
                    .write_sample_metadata(module_sample_key(rack, zone, module))?;
                self.assets.invalidate_samples();
                self.sync_loaded_samples();
                self.feedback.show(message);
                out.samples_changed = true;
                Ok(out)
            }
            SessionOp::FileSelection { request, path } => {
                let dialog =
                    self.editor
                        .consume_dialog(&request, self.dialog_context(), path.clone())?;
                let outcome = self.execute_dialog_outcome(dialog)?;
                if let Some(path) = path {
                    self.editor.accept_dialog_path(&path);
                }
                Ok(outcome)
            }
            SessionOp::Confirm(verb) => self.confirm(verb),
            SessionOp::Quit => Ok(self.request_quit()),
        }
    }
}

mod menu;
mod outcomes;
mod studio;
mod target;

#[cfg(test)]
mod material_tests;
