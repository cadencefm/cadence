//! Composition root. Only this module owns the complete session.
use super::zones::{ZoneAddition, ZoneEdit};
use super::EditDecision;
use super::{
    self as dispatch, material,
    playback::{self, Playback},
    ExplicitTake, RegionChange,
};
use super::{parameters::Change, session::IncomingSong};
use crate::browser::BrowserTarget;
use crate::controller::dispatch::playback::assets::{SampleIntent, SampleRequest};
use crate::controller::dispatch::SelectionEdit;
use crate::controller::{
    editor::{Editor, Reply},
    hardware::Hardware,
};
use crate::live_session::{LiveUpdate, MixFlag, SwitchIntent};
use crate::perform::TakeDestination;
use crate::workspace::{PlacementVisit, Visit};
use crate::*;
use cadence_core::config::UserConfig;

/// A staged undo never enters the authored document. A kept passage
/// extension is issued only by the live performance.
enum AuthoredOperation {
    Action(Action),
    Parameter(HandGesture),
    RecordNote {
        note: u8,
        velocity: cadence_core::domain::Velocity,
        lane: Option<Id>,
    },
    Controller(midi::ControlMove),
    Score(ScoreGesture),
    Zone {
        rack: Id,
        zone: u16,
        flag: MixFlag,
        intent: SwitchIntent,
    },
    Bypass(BypassTarget),
    Selection(SelectionEdit),
    Sample(sample_deck::SampleEdit),
    Browse(BrowserTarget),
    ZoneEdit(Id, u16, ZoneEdit),
    ZoneAddition(Id, ZoneAddition),
    Timing(TimingChange),
    InstallPreset(Id, Box<cadence_core::presets::RackPreset>),
    SaveGroove(Id),
    Submit(Box<super::authoring::Submission>),
    Clipboard(clipboard::ClipboardOp),
    Land(bounce::SampleLandingSpec),
    Save(document::ProjectWrite),
    History(HistoryStep),
    Extend(overrides::KeepExtension),
}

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
        let doc = Document::new(
            project,
            flags,
            destination,
            asset_base,
            Arc::clone(&groove_bank),
        )?;
        let playback = Playback::new(doc, preferences.get().auto_record_takes)?;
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
                    match self.on_authored_song(AuthoredOperation::Extend(extension)) {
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
        self.feedback.show(message);
        Ok(out)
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
            Plan::Command(action) => self.execute(action)?,
            Plan::Save(save) => return self.save_asset(save),
            Plan::Write(edit) => self.publish(edit)?,
        };
        self.editor.sheet_outcome(None);
        if self.playback.is_any_auditioning() {
            outcome.merge(self.stop_audition()?);
        }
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
            .and_then(|reply| self.respond(reply));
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
                match self.cue(step as usize, self.playback.playing(), None) {
                    Ok(cue) => outcome.merge(cue),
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

    /// Resolve each input once. Reconcile the visible windows after either
    /// acceptance or rejection, without handing a caller an execution context.
    pub fn apply(&mut self, command: impl Into<Command>) -> Result<Outcome> {
        let result = self.dispatch(command.into());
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
        use midi::{Operation, Turn};
        let (mut out, line1, line2) = match op {
            Operation::Unmapped => return Ok((Outcome::default(), "unmapped".into())),
            Operation::Command(command, label) => {
                let launch = match command.as_ref() {
                    Command::Action(Action::Launch { lane, entry, .. }) => {
                        Some(self.playback.lane_launch_label(*lane, entry.node))
                    }
                    _ => None,
                };
                let out = self.dispatch(*command)?;
                if let Some(name) = launch {
                    (out, "Launch Slot".into(), name)
                } else if let Some(action) = label {
                    (out, action.label().into(), self.status().to_owned())
                } else {
                    return Ok((out, self.status().to_owned()));
                }
            }
            Operation::Switch { lane, flag, intent } => {
                let out = self.change_mix(MixTarget::Lane(lane), flag, intent)?;
                let (name, state) = self.midi_surface().switch_display(lane, flag);
                (out, name, state)
            }
            Operation::Section(index) => {
                let Some(section) = self.document().project().sections.get(index) else {
                    return Ok((Outcome::default(), String::new()));
                };
                let name = section.name.clone();
                let out = self.dispatch(StudioCommand::JumpSection(section.id).into())?;
                (out, format!("Section {}", index + 1), name)
            }
            Operation::Tap => {
                if let Some(bpm) = self.hardware.tap() {
                    let out = self.execute(Action::SetTempo { bpm })?;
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
                    let reply = self.editor.navigate(
                        self.playback.document(),
                        &self.assets,
                        navigation::Motion::By(delta),
                    );
                    self.respond(reply)?
                };
                let (name, value) = self.midi_surface().selection_display(self.status());
                (out, name, value)
            }
            Operation::Confirm => {
                let reply = if self.editor.macros_focused() {
                    Reply::Learn(None)
                } else if self.editor.devices_focused() {
                    self.editor.device_verb(
                        &self.playback,
                        &self.assets,
                        &self.hardware,
                        commands::TargetVerb::ActivateOrOpen,
                    )?
                } else if self.editor.deck_focused() {
                    Reply::OpenCurrent
                } else {
                    Reply::command(StudioCommand::PlayOrStopPreview)
                };
                let out = self.respond(reply)?;
                (out, "Confirm".into(), self.status().to_owned())
            }
            Operation::Control {
                mapping,
                address,
                raw,
                continuous,
            } => {
                let params = Parameters::for_edit(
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
                let mut out = self.on_authored_song(AuthoredOperation::Controller(change))?;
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
                    match self.on_authored_song(AuthoredOperation::RecordNote {
                        note,
                        velocity,
                        lane,
                    }) {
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
            self.parameters(),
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
            return self.respond(Reply::Message("No MIDI target selected to unlearn".into()));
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
        self.apply(DecodedKey {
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
            .map(|key| self.apply(key))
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
            .and_then(|reply| self.respond(reply));
        self.editor.finish_key(before);
        result
    }

    fn dispatch(&mut self, command: Command) -> Result<Outcome> {
        match command {
            Command::BeginDrag => {
                self.playback.finish_gesture();
                self.editor.begin_drag(self.playback.document().revision());
                Ok(Outcome::default())
            }
            Command::EndDrag => {
                self.editor.end_drag();
                self.playback.finish_gesture();
                Ok(Outcome::default())
            }
            Command::Key(key) => self.press(key),
            Command::Midi(event) => self.midi_input(event),
            Command::ArmFromHere => {
                self.playback.arm_from_here();
                Ok(Outcome::default())
            }
            Command::OpenMenu(target, origin) => self.respond(Reply::Radial(target, origin)),
            Command::Recover {
                checkpoint,
                project,
                flags,
            } => self.recover(&checkpoint, *project, flags),
            Command::WriteProjectCopy(path) => {
                self.save_document(document::SaveRequest::Copy(path))
            }
            Command::SupplyPresets(presets) => {
                self.assets.supply_presets(presets);
                if self.editor.reconcile_presets(self.assets.presets()) {
                    self.preview_browser_selection()
                } else {
                    Ok(Outcome::default())
                }
            }
            Command::FileSelection { request, path } => {
                let reply =
                    self.editor
                        .consume_dialog(&request, self.dialog_context(), path.clone())?;
                let outcome = self.respond(reply)?;
                if let Some(path) = path {
                    self.editor.accept_dialog_path(&path);
                }
                Ok(outcome)
            }
            Command::Confirm(verb) => self.confirm(verb),
            Command::Action(action) => self.execute(action),
            Command::Browser(action) => {
                let reply = self.editor.browser_action(self.document(), action)?;
                self.respond(reply)
            }
            Command::ToggleMute(target) => {
                self.change_mix(target, MixFlag::Mute, SwitchIntent::Toggle)
            }
            Command::ToggleSolo(target) => {
                self.change_mix(target, MixFlag::Solo, SwitchIntent::Toggle)
            }
            Command::ToggleBypass(target) => {
                self.on_authored_song(AuthoredOperation::Bypass(target))
            }
            Command::Take(gesture) => {
                if let Some(message) = self.playback.take_cursor(gesture) {
                    self.feedback.show(message);
                }
                Ok(Outcome::default())
            }
            Command::Score(change) => self.on_authored_song(AuthoredOperation::Score(change)),
            Command::Workspace(operation) => self.reframe(operation),
            Command::Pointer(operation) => self.pointer(operation),
            Command::Studio(command) => {
                let reply = command.resolve(
                    &mut self.editor,
                    &self.playback,
                    &self.assets,
                    self.hardware.capture().devices().tab,
                )?;
                self.respond(reply)
            }
            Command::Parameter(change) => {
                self.on_authored_song(AuthoredOperation::Parameter(change))
            }
            Command::Cursor(cursor) => {
                self.move_cursor(cursor);
                Ok(Outcome::default())
            }
        }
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
                Kind::Take => return self.execute(Action::LoadTake { path }),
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
                        self.execute(Action::LoadGrooveBank { path })?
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
        let out =
            self.on_authored_song(AuthoredOperation::InstallPreset(rack, Box::new(preset)))?;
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
                match message {
                    Some(label) => self.feedback.show(label),
                    None => self.feedback.clear(),
                }
            }
            TileUpdate::Message(message) => self.feedback.show(message),
            TileUpdate::Unchanged => {}
        }
        Ok(Outcome::default())
    }

    fn pointer(&mut self, operation: PointerOp) -> Result<Outcome> {
        use pointer::{OverlayOp, SheetOp, ViewportOp};
        let scrolling = matches!(
            operation,
            PointerOp::Viewport(ViewportOp::ScrollDeck { .. } | ViewportOp::ScrollGraph { .. })
                | PointerOp::Overlay(OverlayOp::Sheet(_, SheetOp::Scroll(_)))
        );
        let anchors = (!scrolling).then(|| self.editor.workspace().viewport_anchors());
        if !matches!(operation, PointerOp::Drag(_)) && !self.editor.input().drag().is_active() {
            self.playback.finish_gesture();
        }
        let before = self.document().revision();
        let result = self
            .editor
            .resolve_pointer(
                operation,
                &self.playback,
                &self.assets,
                self.hardware.config(),
            )
            .and_then(|reply| self.respond(reply));
        self.editor
            .finish_pointer(before, self.playback.document().revision(), anchors);
        if let Err(error) = &result {
            self.feedback.show(format!("{error:#}"));
        }
        result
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
        let reply = command.resolve(&mut self.editor, &self.playback, &self.assets, target)?;
        self.respond(reply)
    }

    fn reveal_target(&mut self) -> Result<bool> {
        let Some(reply) = self.editor.pointed_subject(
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
        self.respond(reply)?;
        Ok(true)
    }

    fn respond(&mut self, reply: Reply) -> Result<Outcome> {
        match reply {
            Reply::Back => {
                if self
                    .playback
                    .performance()
                    .pending()
                    .iter()
                    .any(|p| !matches!(p.change, cadence_core::live::Change::Song { .. }))
                {
                    return self.execute(Action::CancelPending { all: false });
                }
                return self.reframe(WorkspaceOp::Back);
            }
            Reply::Target(verb, modifiers) => {
                if !self.reveal_target()? {
                    return Ok(Outcome::default());
                }
                if self
                    .editor
                    .workspace()
                    .focused_canvas()
                    .is_some_and(|c| verb.suspends_follow(c))
                {
                    self.interrupt_follow();
                }
                let reply = verb.resolve(
                    &mut self.editor,
                    &self.playback,
                    &self.assets,
                    &self.hardware,
                    modifiers,
                )?;
                return self.respond(reply);
            }
            Reply::RadialTarget => {
                let (target, origin) = self.commands().menu().radial_target_from_hover_or_focus();
                if !self.reveal_target()? {
                    return Ok(Outcome::default());
                }
                return self.respond(Reply::Radial(target, origin));
            }
            Reply::Radial(target, origin) => {
                if target == RadialTarget::Leader(RadialLeader::Lens) {
                    if let Some(tile) = self
                        .editor
                        .workspace()
                        .hovered_context()
                        .and_then(|h| h.tile)
                    {
                        self.reframe(WorkspaceOp::FocusTile(tile))?;
                    }
                }
                let (menu, prompt) = self.commands().menu().start(target, origin);
                self.editor.show_radial(menu);
                self.feedback.show_radial(prompt);
            }
            Reply::Petal(command) => {
                if !command.retain_menu() {
                    self.dismiss()?;
                }
                let reply = command.resolve(&mut self.editor, &self.playback, &self.assets)?;
                return self.respond(reply);
            }
            Reply::BindRing(address, label) => {
                let child = self
                    .commands()
                    .menu()
                    .build_param_bind_ring(address, &label);
                if let Some(prompt) = self.editor.enter_binding_ring(child) {
                    self.feedback.show_radial(prompt)
                }
            }
            Reply::NoteEntry(node, step, field) => {
                let reply = self
                    .fields()
                    .begin_note_sculpt_value_input(node, step, field)?;
                return self.respond(reply);
            }
            Reply::Unlearn => return self.unlearn_midi_target(),
            Reply::Done => {}
            Reply::LeaveFollow(label) => {
                self.finish_selection(workspace::CursorEffect::LeaveFollow);
                if let Some(label) = label {
                    self.feedback.show(label);
                }
            }
            Reply::Seek(step) => {
                self.move_cursor(Cursor::Score(None, step));
                return self.execute(Action::CueSelection {
                    play: self.playback.playing(),
                });
            }
            Reply::ReplaceLaneRack(id) => {
                let reply = self
                    .editor
                    .open_replace_lane_rack(self.playback.document(), id)?;
                return self.respond(reply);
            }
            Reply::AssignMacro(index) => {
                self.move_cursor(Cursor::Macro(index.into()));
                self.set_status(format!(
                    "Drag to a dial or fader to assign M{}",
                    usize::from(index) + 1
                ));
            }
            Reply::MacroPosition { index, value } => {
                self.move_cursor(Cursor::MacroBinding {
                    index,
                    binding: None,
                });
                return self
                    .dispatch(HandGesture::Position(ParamRef::Macro { index }, value).into());
            }
            Reply::Scrub { index, norm } => {
                let reply = self.editor.scrub_petal(index, norm);
                return self.respond(reply);
            }
            Reply::Zoom(zoom) => {
                if let Some(message) = self.editor.zoom_focused(&self.playback, &self.assets, zoom)
                {
                    self.feedback.show(message);
                }
            }
            Reply::ScrollDevices(delta) => self.hardware.scroll_device_rows(delta),
            Reply::Card(motion) => {
                self.editor
                    .navigate_card(self.playback.document(), &self.assets, motion)
            }
            Reply::SampleFolder(path) => self
                .feedback
                .show(self.editor.apply_workflow_sample_folder(path)?),
            Reply::ChooseFolder => return self.issue_dialog(file_hub::DialogTarget::Workflow),
            Reply::SubmitSheet(submission) => {
                let result = self.on_authored_song(AuthoredOperation::Submit(submission));
                return match result {
                    Ok(outcome) => Ok(outcome),
                    Err(error) => {
                        let message = format!("{error:#}");
                        self.editor.sheet_outcome(Some(&message));
                        self.feedback.show(message);
                        Ok(Outcome::default())
                    }
                };
            }
            Reply::PresentSheet(sheet) => {
                let mut out = self.cancel_active_preview_browser()?;
                self.feedback.show(self.editor.show_properties(sheet));
                out.merge(self.hardware.release_held());
                return Ok(out);
            }
            Reply::ReleaseNotes => return Ok(self.hardware.release_held()),
            Reply::Message(message) => self.feedback.show(message),
            Reply::Command(command) => return self.dispatch(command),
            Reply::Offer(picker) => {
                let reply = self.editor.open_picker(*picker);
                return self.respond(reply);
            }
            Reply::Visit(visit) => return self.visit(visit),
            Reply::ControlVisit(visit, target) => {
                let out = self.visit(visit)?;
                self.editor.reveal_parameter(
                    self.playback.document(),
                    Parameters::for_edit(
                        &self.playback,
                        &self.assets,
                        self.editor.workspace().arrange().step,
                    ),
                    target,
                );
                return Ok(out);
            }
            Reply::Audition(request) => return self.audition(request),
            Reply::Clipboard(op) => return self.on_authored_song(AuthoredOperation::Clipboard(op)),
            Reply::Select(edit) => {
                return self.on_authored_song(AuthoredOperation::Selection(edit))
            }
            Reply::SelectDevice { row, activate } => {
                if self.hardware.select_device_row(row).is_some() && activate {
                    let reply = self.editor.device_verb(
                        &self.playback,
                        &self.assets,
                        &self.hardware,
                        commands::TargetVerb::ActivateOrOpen,
                    )?;
                    return self.respond(reply);
                }
            }
            Reply::KeepMarkedTake => {
                let take = self.playback.takes();
                let start = take.mark_start.unwrap_or(take.cursor_bar);
                let end = take.mark_end.unwrap_or(take.cursor_bar);
                let outcome = self.execute(Action::KeepRange {
                    start_bar: start.min(end) + 1,
                    end_bar: start.max(end) + 1,
                })?;
                self.playback.take_cursor(TakeGesture::Finish);
                return Ok(outcome);
            }
            Reply::LaunchPart(slot) => {
                let lane = self
                    .editor
                    .input()
                    .lane_layer()
                    .context("Lane layer closed")?;
                let entry = self.playback.lane_launch_at(lane, slot)?;
                let out = self.execute(Action::Launch {
                    lane,
                    entry,
                    at: None,
                })?;
                self.editor.consume_lane_layer();
                return Ok(out);
            }
            Reply::ActivateMacro => {
                let reply = self.editor.macro_verb(
                    &self.playback,
                    &self.assets,
                    commands::TargetVerb::ActivateOrOpen,
                )?;
                return self.respond(reply);
            }
            Reply::Control(row, action) => {
                let parameters = Parameters::for_edit(
                    &self.playback,
                    &self.assets,
                    self.editor.workspace().arrange().step,
                );
                let reply =
                    self.editor
                        .control_row(self.playback.document(), parameters, row, action)?;
                return self.respond(reply);
            }
            Reply::OpenCurrent => {
                let reply = self.editor.open_current(&self.playback, &self.assets)?;
                return self.respond(reply);
            }
            Reply::Browse(target) => {
                return self.on_authored_song(AuthoredOperation::Browse(target))
            }
            Reply::OpenParameter(address) => {
                let request = self
                    .fields()
                    .begin_param_value_input(address, String::new())?;
                return self.respond(request);
            }
            Reply::Prompt(input, label) => {
                if self
                    .editor
                    .present_value(input, self.playback.document().project())
                {
                    self.interrupt_follow();
                }
                self.feedback.show(label);
                return Ok(self.hardware.release_held());
            }
            Reply::SubmitField => return self.submit_field(),
            Reply::Dismiss => return self.dismiss(),
            Reply::Jam(enabled) => return self.change_performance_mode(enabled),
            Reply::Help(tab, scroll) => {
                let entries = self.commands().studio_shortcuts().help_entries();
                let reply = self.editor.open_help_overlay(entries, tab, scroll);
                return self.respond(reply);
            }
            Reply::Palette => {
                let palette = self.commands().palette();
                self.editor.open_palette(palette);
                self.feedback.clear();
            }
            Reply::ResetPickup(label) => {
                self.hardware.reset_midi_pickup();
                self.feedback.show(label.into());
            }
            Reply::Presets(rack) => return self.browse_presets(rack),
            Reply::Grooves(device) => return self.browse_grooves(device),
            Reply::Setting(change) => return self.change_preference(change),
            Reply::ResetConfig => {
                self.activate_config(self.hardware.reset_preferences())?;
                self.reload_sample_library_from_config();
                self.feedback.show("Settings reset to defaults".into());
                if let Some(key) = self.commands().shortcut_hint(StudioCommand::SaveConfig) {
                    self.feedback.append(&format!(" · {key} saves config.json"));
                }
            }
            Reply::CyclePicker => {
                let reply = self
                    .editor
                    .open_cycle_boundary_picker(self.playback.document())?;
                return self.respond(reply);
            }
            Reply::SettingsFolder(kind) => {
                return self.issue_dialog(file_hub::DialogTarget::Settings(kind))
            }
            Reply::SaveProject => return self.save_document(document::SaveRequest::Current(None)),
            Reply::NewProject => return self.request_new_project(),
            Reply::JamNote {
                key,
                midi,
                velocity,
                sustain,
            } => {
                let project = self.document().project();
                let Some(attack) = self.editor.jam_attack(project, midi, velocity, sustain)? else {
                    return self.audition(AuditionRequest::JamNote { midi, velocity });
                };
                self.assets.rack_samples_ready(project, attack.rack_id)?;
                return Ok(self.hardware.play_jam_key(key, attack));
            }
            Reply::FireStage => {
                let update = self
                    .playback
                    .fire_from_jam(self.editor.workspace().arrange().step)?;
                return Ok(update.map(|u| self.report_live(u)).unwrap_or_default());
            }
            Reply::ClearLaneFlag(flag) => {
                let update = self.playback.clear_every_lane_flag(flag)?;
                return Ok(self.report_live(update));
            }
            Reply::ReviewStage => {
                use crate::live_session::Review;
                match self.playback.review_stage()? {
                    Review::Started => self.set_status("Staging live changes"),
                    Review::Exited => self.set_status("Exited staging"),
                    Review::Pending => {
                        return self.respond(Reply::Radial(
                            RadialTarget::Leader(RadialLeader::Stage),
                            self.editor.workspace().radial_origin(),
                        ))
                    }
                }
            }
            Reply::Learn(address) => return self.midi_learn(address),
            Reply::MidiRecord => {
                self.playback.finish_gesture();
                let update = self.hardware.toggle_midi_record(self.playback.playing());
                let mut out = self.device_outcome(update);
                self.sync_midi_feedback(&mut out);
                return Ok(out);
            }
            Reply::Picked(choice) => {
                let mut out = if self.playback.is_any_auditioning() {
                    self.stop_audition()?
                } else {
                    Outcome::default()
                };
                let next = self
                    .editor
                    .activate_pick(&self.playback, &self.assets, *choice)?;
                out.merge(self.respond(next)?);
                return Ok(out);
            }
            Reply::PickerCancelled(message) => {
                let out = if self.playback.is_any_auditioning() {
                    self.stop_audition()?
                } else {
                    Outcome::default()
                };
                self.feedback.show(message.into());
                return Ok(out);
            }
            Reply::Device(choice) => return self.request_device(choice),
            Reply::ZoneEdit(rack, zone, change) => {
                return self.on_authored_song(AuthoredOperation::ZoneEdit(rack, zone, change))
            }
            Reply::ZoneAddition(rack, change) => {
                return self.on_authored_song(AuthoredOperation::ZoneAddition(rack, change))
            }
            Reply::SaveGroove(id) => {
                let Some(device) =
                    id.or_else(|| self.editor.active_filter_device(self.document().project()))
                else {
                    self.set_status("Select a Filter effect first");
                    return Ok(Outcome::default());
                };
                return self.on_authored_song(AuthoredOperation::SaveGroove(device));
            }
            Reply::InstallPreset(rack, preset) => {
                return self.on_authored_song(AuthoredOperation::InstallPreset(rack, preset))
            }
            Reply::Preview => return self.preview_browser_selection(),
            Reply::KeepTrial(label) => {
                let out = self.cancel_active_preview_browser()?;
                self.feedback.show(label);
                return Ok(out);
            }
            Reply::SampleIntent(intent) => return self.sample_intent(intent),
            Reply::SelectSample { request, accept } => {
                if self.editor.overlays().browser().is_some()
                    && self.assets.request_sample(&self.io, request)?
                {
                    self.editor.sample_selection_result(None);
                    return if accept {
                        self.sample_intent(SampleIntent::Accept)
                    } else {
                        self.audition(AuditionRequest::EndPreview)
                    };
                }
            }
            Reply::SampleCommand(target, command) => return self.sample_command(target, command),
            Reply::Devices { tab, open } => {
                if open {
                    self.reframe(WorkspaceOp::OpenDeck(DeckKind::Midi))?;
                }
                self.feedback.show(self.hardware.show_device_tab(tab));
                self.move_cursor(Cursor::Control(0));
            }
            Reply::File(op) => return self.file_operation(op),
            Reply::Files(change) => {
                let outcome = if matches!(change, file_hub::Navigation::Reload) {
                    self.reload_presets()?
                } else {
                    Outcome::default()
                };
                let sources = file_hub::Listing {
                    io: self.io.as_ref(),
                    doc: self.playback.document(),
                    config: self.hardware.config(),
                    assets: &self.assets,
                };
                let reply = self.editor.browse_files(&sources, change)?;
                let mut out = outcome;
                out.merge(self.respond(reply)?);
                return Ok(out);
            }
            Reply::Hub(target) => {
                let (hub, label) = target.prepare(&self.file_defaults());
                self.editor.open_file_hub(hub);
                self.feedback.show(label);
            }
            Reply::Quit => return Ok(self.request_quit()),
            Reply::Timing(change) => {
                return self.on_authored_song(AuthoredOperation::Timing(change))
            }
            Reply::LatencyTrim(ms) => {
                return self.request_device(preferences::InputEdit::Latency(ms).into())
            }
            Reply::SampleEdit(edit) => {
                return self.on_authored_song(AuthoredOperation::Sample(edit))
            }
            Reply::SampleSeek { frame, frames } => self.editor.seek_sample(frame, frames),
            Reply::SampleSetting(setting) => self
                .feedback
                .show(self.editor.change_sample_setting(setting)),
            Reply::ExportGroove(plan) => {
                return self.publish_groove(document::GrooveRequest::Submit(Arc::new(plan)))
            }
        }
        Ok(Outcome::default())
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
            match visit.message {
                Some(message) => self.feedback.show(message),
                None => self.feedback.clear(),
            }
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
                return self.dispatch(StudioCommand::LayoutPreset(index).into())
            }
            Effect::Monitor(visible) => {
                out = self.execute(Action::SetMonitor { visible })?;
                self.hardware.remember_monitor(visible);
                return Ok(out);
            }
            Effect::Follow(mode) => {
                out = self.execute(Action::SetFollow {
                    enabled: mode == cadence_core::follow::FollowMode::Active,
                })?;
                format!("Default follow: {}", mode.label())
            }
            Effect::RecordTakes(armed) => {
                out = self.execute(Action::SetTakeArmed { armed })?;
                self.hardware.remember_take_arming(armed);
                format!(
                    "Auto-record takes: {} (live take {})",
                    if armed { "on" } else { "off" },
                    if self.playback.takes().armed {
                        "armed"
                    } else {
                        "disarmed"
                    }
                )
            }
            Effect::ProjectTiming(change) => {
                return self.on_authored_song(AuthoredOperation::Timing(change))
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
        }
        Ok(app)
    }

    fn apply_inspect_assets(&self) -> Outcome {
        Outcome {
            inspection: Some(InspectionReport::Assets(
                self.assets.inspect_assets(self.document().compiled()),
            )),
            ..Outcome::default()
        }
    }

    fn apply_reload_samples(&mut self) -> Outcome {
        self.assets.invalidate_samples();
        self.sync_loaded_samples();
        self.set_status(format!(
            "Reloaded samples · {} unavailable",
            self.assets.resolved().issues().len()
        ));
        Outcome {
            samples_changed: true,
            ..Outcome::default()
        }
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
        let bundle = self.durable_document().portable_bundle()?;
        let report = self.io.save_portable_bundle(&bundle, target_dir)?;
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
            return self.execute(Action::New { title: None });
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
                return self.on_authored_song(AuthoredOperation::Zone {
                    rack,
                    zone,
                    flag,
                    intent,
                });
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
            parameters: self.parameters(),
            drag: self.editor.input().drag(),
        }
    }

    /// A returned render can only land on its bound document and destination.
    pub fn complete_bounce(
        &mut self,
        request: &BounceRequest,
        duration_sec: f64,
    ) -> Result<Outcome> {
        self.on_authored_song(AuthoredOperation::Land(request.landing(duration_sec)))
    }

    fn publish_optional(&mut self, edit: Option<document::SongEdit>) -> Result<Outcome> {
        match edit {
            Some(edit) => self.publish(edit),
            None => Ok(Outcome::default()),
        }
    }

    fn publish(&mut self, edit: document::SongEdit) -> Result<Outcome> {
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
        Ok(out)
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
        use playback::AuditionStop;
        let stopped = self.playback.stop_audition()?;
        self.assets.cancel_sample_audition();
        let Some(stopped) = stopped else {
            return Ok(Outcome::default());
        };
        let mut out = match stopped {
            AuditionStop::Preview => {
                self.set_status("Stopped audition");
                Outcome::default()
            }
            AuditionStop::Layer | AuditionStop::Solo(_) => {
                let mut out = self.hardware.release_held();
                if let AuditionStop::Solo(step) = stopped {
                    out.transport.push(TransportIntent::Play { playing: false });
                    out.transport.push(TransportIntent::Seek { step });
                    self.set_status("Stopped audition · returned to song");
                } else {
                    self.set_status("Stopped audition · live playback continues");
                }
                out.changed = true;
                out
            }
        };
        out.audition = Some(AuditionCommand::Stop);
        Ok(out)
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
            Decision::Run(action) => self.execute(action),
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
            .on_authored_song(AuthoredOperation::Land(landing))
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
            SavePlan::Confirm(path) => {
                self.editor
                    .open_confirm_overlay(ConfirmAction::ReplaceProject(
                        path,
                        self.durable_document().stamp(),
                    ));
            }
            SavePlan::Write(write, after) => {
                let mut out = self.on_authored_song(AuthoredOperation::Save(write))?;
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
            ),
            DocumentPath::Suggested(untitled_path),
        )
    }

    /// Apply an [`Action`] after verifying an optional expected document revision.
    pub fn apply_checked(
        &mut self,
        expected_revision: Option<u64>,
        action: Action,
    ) -> Result<Outcome> {
        self.check_revision(expected_revision)?;
        self.apply(action)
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
        let bank = self.assets.prepare_grooves(self.io.as_ref(), path)?;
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
        self.assets
            .request_sample(&self.io, SampleRequest::Open(preferred))?;
        self.editor
            .start_sample_search(self.playback.document(), target);
        let mut out = self.hardware.release_held();
        out.merge(self.audition(AuditionRequest::EndPreview)?);
        self.feedback.show("Sample Browser".into());
        Ok(out)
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
            Some(SampleIntent::Accept) => self.apply(BrowserAction::Load),
            Some(SampleIntent::Audition) => self.apply(BrowserAction::Audition),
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
                let reply = self.editor.draft_sample(
                    &self.playback,
                    &self.assets,
                    chosen.locator,
                    chosen.name,
                    matches!(target, BrowserTarget::NewSampler),
                )?;
                self.respond(reply)?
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
        let reply = self.fields().begin_save_filter_groove_input(
            prompt.save,
            prompt.current,
            prompt.initial,
        )?;
        self.respond(reply)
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

    /// A rejected command restores the trial only while it still owns the
    /// browser and the same authored revision.
    fn on_authored_song(&mut self, operation: AuthoredOperation) -> Result<Outcome> {
        let preview = self.suspend_preview()?;
        let result = match operation {
            AuthoredOperation::InstallPreset(rack, preset) => self.install_preset(rack, *preset),
            AuthoredOperation::SaveGroove(device) => self.show_groove_export(device),
            AuthoredOperation::Submit(submission) => self.submit_sheet(*submission),
            AuthoredOperation::Timing(change) => change
                .plan(self.document().authored_project())
                .and_then(|plan| self.publish_optional(plan)),
            AuthoredOperation::ZoneEdit(id, zone, change) => {
                self.edit_zone(Some(id), Some(zone), change)
            }
            AuthoredOperation::ZoneAddition(id, change) => self.add_zone(Some(id), change),
            AuthoredOperation::Browse(target) => self.browse_samples(target),
            AuthoredOperation::Sample(edit) => self
                .durable_document()
                .plan_sample(self.editor.workspace(), self.editor.input().drag(), edit)
                .and_then(|plan| self.apply_edit_decision(plan)),
            AuthoredOperation::Selection(edit) => self
                .selection_plan()
                .plan(edit)
                .and_then(|plan| self.apply_edit_decision(plan)),
            AuthoredOperation::Clipboard(op) => self.apply_clipboard(op),
            AuthoredOperation::Action(action) => self.execute(action),
            AuthoredOperation::Zone {
                rack,
                zone,
                flag,
                intent,
            } => self
                .document()
                .zone_switch(rack, zone, flag, intent)
                .and_then(|edit| self.publish(edit)),
            AuthoredOperation::Bypass(target) => self.change_bypass(target, SwitchIntent::Toggle),
            AuthoredOperation::Land(spec) => self
                .durable_document()
                .plan_landing(spec)
                .and_then(|edit| self.publish(edit)),
            AuthoredOperation::Save(write) => self.publish_project(write),
            AuthoredOperation::History(step) => self.change_history(step),
            AuthoredOperation::Score(change) => self
                .score_planner()
                .plan(change)
                .and_then(|plan| self.publish_optional(plan)),
            AuthoredOperation::RecordNote {
                note,
                velocity,
                lane,
            } => self.record_midi_note(note, velocity, lane),
            AuthoredOperation::Controller(control) => self.apply_controller(control),
            AuthoredOperation::Parameter(change) => {
                let plan = self.parameters().gesture(
                    change,
                    self.editor.input().drag(),
                    self.editor.workspace().arrange(),
                );
                plan.and_then(|change| self.apply_parameter(change))
            }
            AuthoredOperation::Extend(extension) => self.playback.extend_passage(extension),
        };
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

    fn execute(&mut self, action: Action) -> Result<Outcome> {
        match action {
            // Transport, live mix and inspection can follow a trial. File
            // operations decide when to adopt a successfully prepared result.
            Action::GetState => Ok(Outcome::default()),
            // History suspends a browser trial only when stepping the document.
            Action::Undo => match self.playback.unstage() {
                Some(message) => {
                    self.feedback.show(message);
                    Ok(Outcome::default())
                }
                None => self.on_authored_song(AuthoredOperation::History(HistoryStep::Undo)),
            },
            Action::Redo => self.on_authored_song(AuthoredOperation::History(HistoryStep::Redo)),
            Action::InspectArrangementEvent { event } => {
                self.editor.inspect_event(self.playback.document(), event)
            }
            Action::InspectAssets => Ok(self.apply_inspect_assets()),
            Action::LoadGrooveBank { path } => self.change_groove_bank(Some(&path)),
            Action::ReloadPresets => self.reload_presets(),
            Action::ReloadGrooveBank => self.change_groove_bank(None),
            Action::SaveBundle { dir } => Ok(Outcome {
                bundle: Some(self.save_bundle(&dir)?),
                ..Outcome::default()
            }),
            Action::Inspect { node } => Ok(Outcome {
                inspection: Some(InspectionReport::Node(Box::new(NodeInspection::read(
                    self.document(),
                    self.editor.workspace(),
                    node,
                )))),
                ..Outcome::default()
            }),
            Action::SetLaneMuted { lane, muted } => self.change_mix(
                MixTarget::Lane(lane),
                MixFlag::Mute,
                SwitchIntent::Set(muted),
            ),
            Action::SetLaneSolo { lane, solo } => self.change_mix(
                MixTarget::Lane(lane),
                MixFlag::Solo,
                SwitchIntent::Set(solo),
            ),
            Action::SetRackMuted { rack, muted } => self.change_mix(
                MixTarget::Rack(rack),
                MixFlag::Mute,
                SwitchIntent::Set(muted),
            ),
            Action::SetRackSolo { rack, solo } => self.change_mix(
                MixTarget::Rack(rack),
                MixFlag::Solo,
                SwitchIntent::Set(solo),
            ),
            Action::ClearMeters { rack } => {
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
            Action::Play { playing } => self.play(playing),
            Action::Stop => self.stop(),
            Action::StopAudition => self.stop_audition(),
            Action::AudioPanic => self.apply_audio_panic(),
            Action::Advance { steps } => Ok(self.advance(steps)),
            Action::CueSelection { play } => {
                self.cue(self.editor.workspace().arrange().step as usize, play, None)
            }
            Action::CueSong { step, play } => self.cue(step, play, None),
            Action::CueBar { bar } => self.cue_bar(bar),
            Action::SetFollow { enabled } => Ok(self.change_follow(SwitchIntent::Set(enabled))),
            Action::ToggleFollow => Ok(self.change_follow(SwitchIntent::Toggle)),
            Action::Save { path } => self.save_document(document::SaveRequest::Explicit(path)),
            Action::SaveTake { path } => {
                let destination = match path {
                    Some(path) => TakeDestination::Explicit(ExplicitTake(path)),
                    None => TakeDestination::Proposed(TakeDestination::suggested_path(
                        self.document(),
                        self.io.as_ref(),
                    )?),
                };
                self.save_take(destination)
            }
            Action::DiscardTake => self.change_take(perform::TakeRequest::Discard),
            Action::Load { path } => self.open_source(SessionSource::Open(path)),
            Action::ImportExternal { path } => self.open_source(SessionSource::Import(path)),
            Action::New { title } => self.apply_new(title),
            Action::Export { path, bars } => {
                self.request_export(file_hub::export::Export::explicit(
                    path,
                    bars,
                    self.hardware.effective_audio_sample_rate(0),
                ))
            }

            // Resolve targets and build edits only after suspending the trial.
            // The guard keeps the match exhaustive for every action below.
            _ if self.editor.overlays().is_preview_browser() => {
                self.on_authored_song(AuthoredOperation::Action(action))
            }
            Action::SetArrangeView { view } => {
                self.editor.show_score(self.playback.document(), view)?;
                self.set_status(format!("Score · {}", view.label()));
                Ok(Outcome::default())
            }
            Action::SelectArrangementEvent { event } => {
                let label = self.editor.select_event(self.playback.document(), event)?;
                self.finish_selection(workspace::CursorEffect::LeaveFollow);
                self.feedback.show(label);
                Ok(Outcome::default())
            }
            Action::ReloadSamples => Ok(self.apply_reload_samples()),
            Action::SavePreset { rack, path } => {
                self.save_asset(dispatch::AssetSave::ExplicitPreset { rack, path })
            }
            Action::SelectNode { node } => self.visit(Visit::Node(node)),
            Action::SelectLane { lane } => self.visit(Visit::LaneRack(lane)),
            Action::SelectPlacement { placement } => {
                self.visit(Visit::Placement(PlacementVisit::Named(placement)))
            }
            Action::SelectRack { rack } => self.visit(Visit::Rack(rack)),
            Action::SelectEffect { device } => self.visit(Visit::Effect(device)),
            Action::Edit { edit } => {
                self.publish(document::SongEdit::single(self.document(), edit))
            }
            Action::Transaction { edits } => self.publish(document::SongEdit::transaction(edits)),
            Action::CreateNode { name, body } => {
                self.publish(self.document().apply_create_node(name, body, None)?)
            }
            Action::RenameNode { node, name } => {
                self.publish(self.document().apply_rename_node(node, name)?)
            }
            Action::DeleteNode { node } => self.publish(self.document().delete_node_safe(node)?),
            Action::ResizeNode { node, length } => {
                self.publish(self.document().apply_resize_node(node, length)?)
            }
            Action::SetNodeBypass { node, bypassed } => {
                self.change_bypass(BypassTarget::Node(node), SwitchIntent::Set(bypassed))
            }
            Action::SetNote { node, step, events } => {
                self.publish(self.document().apply_set_note(node, step, events)?)
            }
            Action::SetRhythm { node, step, active } => {
                self.publish(self.document().apply_set_rhythm(node, step, active)?)
            }
            Action::SetValue { node, step, value } => {
                self.publish(self.document().apply_set_value(node, step, value)?)
            }
            Action::SetValueMode { node, mode } => {
                self.publish(self.document().value_mode_edit(node, Some(mode))?)
            }
            Action::VaryNode { base, name } => {
                self.publish(self.document().apply_vary_node(base, name)?)
            }
            Action::DetachNode { node, name } => {
                self.publish(self.document().apply_detach_node(node, name)?)
            }
            Action::SetVariationStep { node, step, events } => self.publish(
                self.document()
                    .apply_set_variation_step(node, step, events)?,
            ),
            Action::ForkNode { source, name } => {
                self.publish(self.document().apply_fork_node(source, name, None)?)
            }
            Action::FreezeNode {
                source,
                name,
                start,
                length,
            } => self.publish(
                self.document()
                    .apply_freeze_node(source, name, start, length)?,
            ),
            Action::ExtractRhythm { source, name } => {
                self.publish(self.document().apply_extract_rhythm(source, name)?)
            }
            Action::ExtractContour { source, name } => {
                self.publish(self.document().apply_extract_contour(source, name)?)
            }
            Action::Wrap {
                site,
                transform,
                side,
                name,
            } => self.publish(self.document().apply_wrap(site, transform, side, name)?),
            Action::Unwrap { site, stage } => {
                self.publish(self.document().apply_unwrap(site, stage)?)
            }
            Action::ReorderChain {
                site,
                stage,
                direction,
            } => self.publish_optional(
                self.document()
                    .apply_reorder_chain(site, stage, direction)?,
            ),
            Action::CreateRack { name, role, sound } => self.create_rack(name, role, sound),
            Action::CreateLane { name, rack } => {
                self.publish(self.document().apply_create_lane(name, rack)?)
            }
            Action::UpdateLane { lane, rack, voice } => {
                self.publish_optional(self.document().apply_update_lane(lane, rack, voice)?)
            }
            Action::PlacedLane {
                name,
                sound,
                length_steps,
                events,
                start_step,
                duration_steps,
                phase,
                voice,
            } => {
                let sound = match sound {
                    PlacedSound::Rack(id) => material::LaneSound::Rack(id),
                    PlacedSound::New(choice) => material::LaneSound::Voice(
                        self.assets
                            .materialize_sound_choice(self.io.as_ref(), &choice, false)?,
                    ),
                };
                self.publish(
                    self.document()
                        .apply_placed_lane(material::PlacedLaneSpec {
                            name,
                            sound,
                            length_steps,
                            events,
                            start_step,
                            duration_steps,
                            phase,
                            voice,
                        })?,
                )
            }
            Action::PlaceNode {
                lane,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            } => self.publish(self.document().apply_place_node(material::PlaceNodeSpec {
                lane,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            })?),
            Action::SetException {
                placement,
                step,
                events,
            } => self.publish(
                self.document()
                    .apply_set_exception(placement, step, events)?,
            ),
            Action::SetParam { address, value } => {
                self.apply_parameter(self.parameters().write_value(address, value, None, false)?)
            }
            Action::SetRackPatch { rack, patch } => self.publish(document::SongEdit::new(
                vec![Edit::ReplaceRackVoice {
                    id: rack,
                    voice: patch,
                }],
                "Updated Rack patch".into(),
            )),
            Action::RackAddModule {
                rack,
                zone,
                kind,
                name,
            } => self.publish(
                self.document()
                    .apply_rack_add_module(rack, zone, kind, name)?,
            ),
            Action::RackRemoveModule { rack, zone, module } => self.publish(
                self.document()
                    .apply_rack_remove_module(rack, zone, module)?,
            ),
            Action::RackRenameModule {
                rack,
                zone,
                module,
                name,
            } => self.publish(
                self.document()
                    .apply_rack_rename_module(rack, zone, module, name)?,
            ),
            Action::RackSetModuleBypass {
                rack,
                zone,
                module,
                bypassed,
            } => self.change_bypass(
                BypassTarget::Module { rack, zone, module },
                SwitchIntent::Set(bypassed),
            ),
            Action::RackSetZoneMuted { rack, zone, muted } => self.change_mix(
                MixTarget::Zone { rack, zone },
                MixFlag::Mute,
                SwitchIntent::Set(muted),
            ),
            Action::RackSetZoneSolo { rack, zone, solo } => self.change_mix(
                MixTarget::Zone { rack, zone },
                MixFlag::Solo,
                SwitchIntent::Set(solo),
            ),
            Action::RackConnectCable {
                rack,
                zone,
                from_module,
                to_module,
                to_port,
                amount,
            } => self.publish(self.document().apply_rack_connect_cable(
                rack,
                zone,
                from_module,
                to_module,
                to_port,
                amount,
            )?),
            Action::RackDisconnectCable { rack, zone, cable } => {
                let edit = self
                    .document()
                    .apply_rack_disconnect_cable(rack, zone, cable)?;
                let outcome = self.publish(edit)?;
                if let Some(undo) = self.commands().shortcut_hint(StudioCommand::Undo) {
                    self.feedback.append(&format!(" · {undo} undoes"));
                }
                Ok(outcome)
            }
            Action::RackPinControl { rack, pin } => {
                self.publish(self.document().apply_rack_pin_control(rack, pin)?)
            }
            Action::RackUnpinControl { rack, index } => {
                self.publish(self.document().apply_rack_unpin_control(rack, index)?)
            }
            Action::RackAddModulator { rack, kind, name } => {
                self.publish(self.document().apply_rack_add_modulator(rack, kind, name)?)
            }
            Action::RackRemoveModulator { rack, modulator } => self.publish(
                self.document()
                    .apply_rack_remove_modulator(rack, modulator)?,
            ),
            Action::RackSetModulatorBypass {
                rack,
                modulator,
                bypassed,
            } => self.change_bypass(
                BypassTarget::RackMod { rack, modulator },
                SwitchIntent::Set(bypassed),
            ),
            Action::RackSetModulatorTriggerLane {
                rack,
                modulator,
                lane,
            } => self.publish(
                self.document()
                    .apply_rack_set_modulator_trigger_lane(rack, modulator, lane)?,
            ),
            Action::RackAddModLink {
                rack,
                from_mod,
                target,
                amount,
            } => self.publish(
                self.document()
                    .apply_rack_add_mod_link(rack, from_mod, target, amount)?,
            ),
            Action::RackRemoveModLink { rack, link } => {
                self.publish(self.document().apply_rack_remove_mod_link(rack, link)?)
            }
            Action::LoadPreset { rack, preset } => self.load_preset(rack, &preset),
            Action::RenameRack { rack, name } => {
                self.publish(self.document().apply_rename_rack(rack, name)?)
            }
            Action::RenameLane { lane, name } => {
                self.publish(self.document().apply_rename_lane(lane, name)?)
            }
            Action::ReorderLane { lane, target_index } => {
                self.publish(self.document().apply_reorder_lane(lane, target_index)?)
            }
            Action::DeleteRack { rack } => self.publish(self.document().delete_rack_safe(rack)?),
            Action::DeleteLane { lane } => self.publish(self.document().delete_lane_safe(lane)?),
            Action::DeletePlacement { placement } => self.publish(
                self.document()
                    .apply_delete_placement(self.editor.workspace().arrange(), placement)?,
            ),
            Action::DeleteSection { section } => {
                self.publish(self.document().delete_section(section)?)
            }
            Action::DeleteModulation { modulation } => {
                self.publish(self.document().apply_delete_modulation(modulation)?)
            }
            Action::DeleteDuck { duck } => self.publish(self.document().apply_delete_duck(duck)?),
            Action::UpdateDuck {
                duck,
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => self.publish_optional(self.document().apply_update_duck(
                duck,
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            )?),
            Action::AddEffect { rack, kind } => {
                self.publish(self.document().apply_add_effect(rack, kind)?)
            }
            Action::DeleteEffect { device } => {
                self.publish(self.document().apply_delete_effect(device)?)
            }
            Action::MoveEffect {
                device,
                rack,
                position,
            } => self.publish(self.document().apply_move_effect(device, rack, position)?),
            Action::SetEffectBypass { device, bypassed } => {
                self.change_bypass(BypassTarget::Effect(device), SwitchIntent::Set(bypassed))
            }
            Action::RenameEffect { device, name } => {
                self.publish(self.document().apply_rename_effect(device, name)?)
            }
            Action::AddLaunchable { lane, entry } => {
                self.publish(self.document().add_launchable(lane, entry)?)
            }
            Action::DropLaunchable { lane, node } => {
                self.publish(self.document().drop_launchable(lane, node)?)
            }
            Action::Launch { lane, entry, at } => self
                .playback
                .gate(lane, Some(entry), at)
                .map(|update| self.report_live(update)),
            Action::Release { lane, at } => self
                .playback
                .gate(lane, None, at)
                .map(|update| self.report_live(update)),
            Action::ReleaseAll { at } => self
                .playback
                .release_all(at)
                .map(|update| self.report_live(update)),
            Action::ToggleLane { lane, at } => self
                .playback
                .toggle_lane(lane, at)
                .map(|update| self.report_live(update)),
            Action::CancelPending { all } => self
                .playback
                .cancel_pending(all)
                .map(|update| self.report_live(update)),
            Action::SetTakeArmed { armed } => self.arm_take(SwitchIntent::Set(armed)),
            Action::ToggleTakeArmed => self.arm_take(SwitchIntent::Toggle),
            Action::LoadTake { path } => self.change_take(perform::TakeRequest::Load(path)),
            Action::KeepOverride { lane } => self.publish(self.playback.plan_keep(lane)?),
            Action::JumpSection { section, at } => self.jump_section(section, at),
            Action::KeepRange { start_bar, end_bar } => {
                self.apply_edit_decision(self.playback.keep_take_range(
                    self.editor.workspace().arrange().step,
                    start_bar,
                    end_bar,
                )?)
            }
            Action::Stage => {
                let message = self.playback.start_stage()?;
                self.set_status(message);
                Ok(Outcome::default())
            }
            Action::FinishStaging { choice } => {
                let update = self
                    .playback
                    .finish_stage(choice, self.editor.workspace().arrange().step)?;
                self.editor.close_stage_review();
                Ok(self.report_live(update))
            }
            Action::SetRackOutput { rack, output } => {
                self.publish(self.document().apply_set_rack_output(rack, output)?)
            }
            Action::SetRackSend {
                rack,
                target,
                amount,
            } => self.publish(self.document().apply_set_rack_send(rack, target, amount)?),
            Action::CreateSection {
                name,
                start_step,
                length_steps,
            } => self.publish(self.document().apply_create_section(
                name,
                start_step,
                length_steps,
            )?),
            Action::PlaceSection {
                section,
                start_step,
            } => self.publish(self.document().apply_place_section(section, start_step)?),
            Action::UnplaceSection { instance } => {
                self.publish(self.document().apply_unplace_section(instance)?)
            }
            Action::MoveSectionInstance {
                instance,
                start_step,
            } => self.publish(
                self.document()
                    .apply_move_section_instance(instance, start_step)?,
            ),
            Action::RenameSection { section, name } => {
                self.publish(self.document().apply_rename_section(section, name)?)
            }
            Action::ResizeSection {
                section,
                length_steps,
            } => self.publish(
                self.document()
                    .apply_resize_section(section, length_steps)?,
            ),
            Action::SetSectionKey { section, key } => {
                self.publish(self.document().apply_set_section_key(section, key)?)
            }
            Action::SetSectionHarmony { section, harmony } => self.publish(
                self.document()
                    .apply_set_section_harmony(section, harmony)?,
            ),
            Action::SetSectionTempo { section, bpm } => {
                self.publish(self.document().apply_set_section_tempo(section, bpm)?)
            }
            Action::SetSectionTimeSignature {
                section,
                time_signature,
            } => self.publish(
                self.document()
                    .apply_set_section_time_signature(section, time_signature)?,
            ),
            Action::SetSectionFeel { section, amount } => {
                self.publish(self.document().apply_set_section_feel(section, amount)?)
            }
            Action::SetSectionValue {
                section,
                address,
                value,
            } => self.publish_optional(self.score_planner().plan(ScoreGesture::Pin {
                pin: ScorePin::section(section, address),
                value,
            })?),
            Action::SetInstanceConductor {
                instance,
                conductor,
            } => self.publish(
                self.document()
                    .apply_set_instance_conductor(instance, conductor)?,
            ),
            Action::SetInstanceValue {
                instance,
                address,
                value,
            } => self.publish_optional(self.score_planner().plan(ScoreGesture::Pin {
                pin: ScorePin::instance(instance, address),
                value,
            })?),
            Action::SetSectionNodeOverride {
                section,
                target,
                replacement,
            } => self.publish(self.document().apply_set_section_node_override(
                section,
                target,
                replacement,
            )?),
            Action::SetInstanceNodeOverride {
                instance,
                target,
                replacement,
            } => self.publish(self.document().apply_set_instance_node_override(
                instance,
                target,
                replacement,
            )?),
            Action::CaptureSection { section, at_step } => {
                self.apply_edit_decision(self.document().capture_section(
                    self.editor.workspace().arrange().step,
                    section,
                    at_step,
                )?)
            }
            Action::DetachSection { section, at_step } => {
                self.apply_edit_decision(self.document().detach_section(
                    self.editor.workspace().arrange().step,
                    section,
                    at_step,
                )?)
            }
            Action::OwnSectionBlock { placement } => {
                self.publish(self.score_planner().own_section_block(placement)?)
            }
            Action::RevertSectionBlock { placement } => {
                self.publish(self.score_planner().revert_section_block(placement)?)
            }
            Action::OpenLocalScope { placement } => self.visit(Visit::LocalScope(placement)),
            Action::SilenceLane {
                lane,
                start_step,
                length_steps,
                section,
                instance,
            } => self.publish(self.document().apply_silence_lane(
                lane,
                start_step,
                length_steps,
                section,
                instance,
            )?),
            Action::UpdatePlacement {
                placement,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            } => self.publish_optional(self.document().apply_update_placement(
                self.editor.workspace().arrange(),
                material::UpdatePlacementSpec {
                    placement,
                    node,
                    start_step,
                    length_steps,
                    phase,
                    offset_steps,
                    context,
                    voice,
                },
            )?),
            Action::SetTempo { bpm } => self.publish(self.document().apply_set_tempo(bpm)?),
            Action::SetTimeSignature { time_signature } => {
                self.publish(self.document().apply_set_time_signature(time_signature)?)
            }
            Action::SetBars { bars } => self.publish(self.document().apply_set_bars(bars)?),
            Action::SetKey { root_midi, scale } => {
                self.publish(self.document().apply_set_key(root_midi, scale)?)
            }
            Action::SetTitle { title } => self.publish(self.document().apply_set_title(title)?),
            Action::SetTiming {
                launch,
                edits,
                late_tolerance_steps,
            } => self.publish_optional(
                TimingChange::Set {
                    launch,
                    edits,
                    late_tolerance_steps,
                }
                .plan(self.document().authored_project())?,
            ),
            Action::SetFilterEnvSource { device, node } => {
                self.publish(self.document().apply_set_filter_env_source(
                    device,
                    node,
                    self.assets.filter_grooves().len(),
                )?)
            }
            Action::SetSongHarmony { node } => {
                self.publish(self.document().set_song_harmony(node)?)
            }
            Action::SetSongFeel { amount } => {
                self.publish(self.document().set_song_feel(amount, false)?)
            }
            Action::SetEndRule { rule } => {
                let label = match rule {
                    EndRule::Loop => "loop to the start",
                    EndRule::Stop => "stop",
                    EndRule::Continue => "keep playing",
                };
                self.publish(document::SongEdit::new(
                    vec![Edit::SetEndRule { end: rule }],
                    format!("At the end the song will {label}"),
                ))
            }
            Action::ToggleLoop => self.change_loop(transport::LoopChange::Toggle),
            Action::DisableLoop => self.change_loop(transport::LoopChange::Disable),
            Action::ClearLoop => self.change_loop(transport::LoopChange::Clear),
            Action::SetLoopRegion {
                start_step,
                length_steps,
            } => self.change_loop(transport::LoopChange::Span {
                start: start_step,
                length: length_steps,
            }),
            Action::LoopSection { section } => {
                self.change_loop(transport::LoopChange::Section(section))
            }
            Action::AddModulation { name, target, node } => {
                self.publish(self.document().apply_add_modulation(name, target, node)?)
            }
            Action::AddDuck {
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => self.publish(self.document().apply_add_duck(
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            )?),
            Action::RestartAudio => self.apply_restart_audio(),
            Action::RescanAudio => self.apply_rescan_audio(),
            Action::RestartLoop => self.restart_loop(),
            Action::SetDeck { visible } => self.reframe(WorkspaceOp::SetDeckVisible(visible)),
            Action::PinDeck { pinned } => self.reframe(WorkspaceOp::SetPinned(pinned)),
            Action::SetMonitor { visible } => self.reframe(WorkspaceOp::SetMonitor(visible)),
            Action::Audition { node, length } => {
                self.audition(AuditionRequest::Node { node, length })
            }
            Action::ZoneSelect { rack, zone } => {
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
            Action::ZoneStep { rack, delta } => {
                let rack = self.voice_target(rack)?;
                self.feedback.show(self.editor.choose_zone(
                    self.playback.document().authored_project(),
                    rack,
                    workspace::ZoneChoice::Step(delta),
                )?);
                Ok(Outcome::default())
            }
            Action::ZoneAdd {
                rack,
                name,
                midi,
                sample_path,
            } => self.add_zone(
                rack,
                ZoneAddition::Pad {
                    name,
                    midi,
                    path: sample_path,
                },
            ),
            Action::ZoneDuplicate { rack, name } => {
                self.edit_zone(rack, None, ZoneEdit::Duplicate(name))
            }
            Action::ZoneRemove { rack } => self.edit_zone(rack, None, ZoneEdit::Remove),
            Action::ZoneSetSample { rack, path } => {
                self.edit_zone(rack, None, ZoneEdit::Sample(path))
            }
            Action::ZoneLoadPreset { rack, preset } => {
                self.edit_zone(rack, None, ZoneEdit::Preset(preset))
            }
            Action::ZoneRename { rack, name } => self.edit_zone(rack, None, ZoneEdit::Rename(name)),
            Action::ZoneSetRange {
                rack,
                low_midi,
                high_midi,
                root_midi,
            } => self.edit_zone(rack, None, ZoneEdit::Range(low_midi, high_midi, root_midi)),
            Action::ZoneSetVelocity {
                rack,
                low_vel,
                high_vel,
            } => self.edit_zone(rack, None, ZoneEdit::Velocity(low_vel, high_vel)),
            Action::ZoneSetChoke { rack, choke_group } => self.edit_zone(
                rack,
                None,
                ZoneEdit::Field {
                    value: crate::zones::ParsedZoneField::ChokeGroup(choke_group),
                    repeat: None,
                },
            ),
            Action::ZoneImportFolder { rack, folder } => {
                self.add_zone(rack, ZoneAddition::Folder(folder))
            }
            Action::SetSamplerRegion {
                rack,
                zone,
                module,
                sample_start,
                sample_end,
                loop_mode,
                loop_start,
                loop_end,
                loop_xfade_ms,
            } => self.publish(self.durable_document().edit_sample_region(
                module_sample_key(rack, zone, module),
                RegionChange {
                    sample_start,
                    sample_end,
                    loop_mode,
                    loop_start,
                    loop_end,
                    loop_xfade_ms,
                },
                None,
            )?),
            Action::SetSamplerSlices {
                rack,
                zone,
                module,
                slices,
            } => self.publish(
                self.durable_document()
                    .apply_set_sampler_slices(rack, zone, module, slices)?,
            ),
            Action::SliceToRackKit {
                rack,
                zone,
                module,
                replace_existing,
                create_node,
                choke_group,
                kit_name,
            } => {
                let plan = self.durable_document().slice_to_kit(
                    module_sample_key(rack, zone, module),
                    self.editor.workspace().arrange().step,
                    replace_existing,
                    create_node,
                    choke_group,
                    kit_name,
                )?;
                self.publish(plan)
            }
            Action::WriteSampleRiffMetadata { rack, zone, module } => {
                let message = self
                    .durable_document()
                    .write_sample_metadata(module_sample_key(rack, zone, module))?;
                self.assets.invalidate_samples();
                self.sync_loaded_samples();
                self.feedback.show(message);
                Ok(Outcome {
                    samples_changed: true,
                    ..Outcome::default()
                })
            }
            Action::ProcessSample {
                rack,
                zone,
                module,
                edit,
            } => {
                let plan = self.durable_document().process_sample(
                    module_sample_key(rack, zone, module),
                    edit,
                    self.editor.workspace().sample().cursor_frame(),
                )?;
                self.publish(plan)
            }
            Action::Bounce {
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
            Action::ToggleAudioRecord => self.toggle_recording(),
            Action::StartAudioRecord {
                mode,
                target,
                place_in_arrange,
                bars,
                name,
            } => self.start_recording(StartRecordingOpts {
                mode,
                target,
                place_in_arrange,
                bars,
                name,
            }),
            Action::StopAudioRecord => self.stop_recording(),
            Action::CancelAudioRecord => Ok(self.cancel_recording()),
            Action::CycleInputMonitor => self.request_device(
                preferences::InputEdit::Monitor(self.config().audio_input_monitor.cycle(1)).into(),
            ),
            Action::SetMidiProfile { profile } => {
                self.request_device(devices::DeviceChoice::Profile(profile))
            }
            Action::SetMidiPadMode { mode } => {
                self.request_device(devices::DeviceChoice::PadMode(mode))
            }
            Action::SetMidiPickup { enabled } => {
                self.request_device(devices::DeviceChoice::Pickup(enabled))
            }
            Action::ConfigureAudioInput {
                device,
                mode,
                latency_ms,
                monitor,
            } => {
                use preferences::InputEdit;
                let edits = [
                    device.map(InputEdit::Device),
                    mode.map(InputEdit::Mode),
                    latency_ms.map(InputEdit::Latency),
                    monitor.map(InputEdit::Monitor),
                ]
                .into_iter()
                .flatten()
                .collect();
                self.request_device(devices::DeviceChoice::Input(edits))
            }
            Action::SetMacro { index, value } => {
                self.apply_parameter(self.parameters().write_macro(index, value, None)?)
            }
            Action::LiveValue { target, value } => {
                self.apply_parameter(self.parameters().live_change(target, value)?)
            }
            Action::ReleaseLiveValues => self.apply_parameter(self.parameters().release_all()),
            Action::KeepLiveValue { target, flatten } => {
                self.apply_parameter(self.parameters().keep_values(
                    Some(target),
                    flatten,
                    self.document().transaction_ids(),
                )?)
            }
            Action::KeepAllLiveValues { flatten } => self.apply_parameter(
                self.parameters()
                    .keep_values(None, flatten, self.document().transaction_ids())?,
            ),
            Action::RenameMacro { index, name } => {
                self.apply_parameter(self.parameters().apply_rename_macro(index, name)?)
            }
            Action::BindMacro {
                index,
                target,
                min,
                max,
            } => self.apply_parameter(
                self.parameters()
                    .apply_bind_macro(index, target, min, max)?,
            ),
            Action::UnbindMacro { index, binding } => {
                self.apply_parameter(self.parameters().apply_unbind_macro(index, binding)?)
            }
            Action::ClearMacro { index } => {
                self.apply_parameter(self.parameters().apply_clear_macro(index)?)
            }
        }
    }
}

#[cfg(test)]
mod material_tests;
