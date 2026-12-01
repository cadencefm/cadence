//! Headless Cluster-Radial-Sheet session controller (`App`) and unidirectional
//! `WorkspaceView` presentation projector for Cadence.

pub mod action;
pub mod apply;
pub mod authoring;
pub mod cluster;
pub mod document;
pub mod host_io;
pub mod jam;
pub mod keys;
pub mod leaf;
pub mod midi;
pub mod radial;
pub mod router;
pub mod score_walk;
pub mod sheet;
pub mod view;

pub use action::{
    Action, AppOutcome, AudioInputConfig, AudioStreamConfig, HostCommand, ParamValueInput,
    SampleBufferOp, StateReport, SubgraphRef,
};
pub use authoring::AuthoringRegisters;
pub use cluster::{
    ClusterSolver, FocusPane, LayoutRect, NavState, SolvedCard, SolvedCluster, SolvedGhostSlot,
    SolvedWire,
};
pub use document::{CoalesceKey, Document, MAX_UNDO_HISTORY};
pub use host_io::{
    is_subgraph_preset_file, AssetRootKind, BundleReport, CoreHostIo, GraphBundleReport, HostIo,
    MemoryHostIo, SampleCatalogEntry, SubgraphPresetEntry, BUNDLE_EXTENSION, BUNDLE_PROJECT_FILE,
};
pub use jam::{JamController, CHROMATIC_JAM_KEYS};
pub use keys::{
    format_key_stroke, normalize_shifted_key, parse_key_stroke, CompassDir, DecodedKey, KeyCode,
    KeyEvent, KeyEventKind, KeyModifiers, KeySequence, KeyStep,
};
pub use leaf::{LeafController, LeafMode};
pub use midi::{
    FeedbackProtocol, MidiDispatchCtx, MidiFeedback, MidiMapping, MidiPadMode, MidiProfile,
    MidiSource, MidiState, MidiTarget, MidiTransportAction, MidiValueMode, TransportLedKind,
    MAX_MIDI_PROFILE_BYTES,
};
pub use radial::{
    PetalRole, PetalTag, RadialEffect, RadialKind, RadialPetal, RadialSession, SheetRequest,
};
pub use score_walk::{
    parse_duration_in, parse_duration_on_bar_map, resolve_endpoint_audition_target, walk_score,
    walk_score_with_live, ScoreSectionSpan, ScoreTimeline,
};
pub use sheet::{SheetBody, SheetKind, SheetSession};
pub use view::{
    AudioTelemetry, BusMeterTelemetry, DynamicsMeterTelemetry, LeafDrawerView, WorkspaceView,
};

use anyhow::{bail, ensure, Result};
use cadence_core::config::UserConfig;
use cadence_core::eval::{compile_audition_plan, compile_graph_project_with_live, AuditionPlan};
use cadence_core::graph::{NodeBody, NodeId, ParamTarget, Project};
use cadence_core::runtime::MidiMessage;
use cadence_core::sampler::SampleData;
use cadence_core::score::ScoreWindow;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

/// Live transport & audition controller state owned by [`App`].
#[derive(Clone, Debug, Default)]
pub struct TransportState {
    pub playing: bool,
    pub step: u64,
    pub step_fraction: f32,
    pub vamp: bool,
    pub follow: bool,
    pub record_armed: bool,
    pub cued_section: Option<(NodeId, Option<u8>)>,
    pub audition_node: Option<NodeId>,
}

/// Top-level headless Cadence session controller.
///
/// Composes focused single-responsibility controllers (`Document`, `NavState`,
/// `RadialSession`, `LeafController`, `JamController`, `SheetSession`,
/// `AuthoringRegisters`, `TransportState`, and `MidiState`) with zero shadow
/// fields duplicating [`cadence_core::graph::ProjectGraph`] state.
pub struct App {
    pub doc: Document,
    pub nav: NavState,
    pub radial: Option<RadialSession>,
    pub leaf: LeafController,
    pub jam: JamController,
    pub sheet: Option<SheetSession>,
    pub authoring: AuthoringRegisters,
    pub transport: TransportState,
    pub midi: MidiState,
    pub live_values: BTreeMap<ParamTarget, f32>,
    pub config: UserConfig,
    pub host_io: Arc<dyn HostIo>,
    pub status: Option<String>,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        Self::from_project(Project::default(), Arc::new(CoreHostIo))
    }

    pub fn with_host_io(host_io: Arc<dyn HostIo>) -> Self {
        Self::from_project(Project::default(), host_io)
    }

    pub fn from_project(project: Project, host_io: Arc<dyn HostIo>) -> Self {
        Self::from_project_with_config(project, UserConfig::default(), host_io)
    }

    pub fn from_project_with_config(
        project: Project,
        config: UserConfig,
        host_io: Arc<dyn HostIo>,
    ) -> Self {
        let start = project.start_section;
        let midi = MidiState::from_config(&config, host_io.as_ref());
        let mut app = Self {
            doc: Document::new(project),
            nav: NavState::new(start),
            radial: None,
            leaf: LeafController::new(),
            jam: JamController::new(),
            sheet: None,
            authoring: AuthoringRegisters::default(),
            transport: TransportState::default(),
            midi,
            live_values: BTreeMap::new(),
            config,
            host_io,
            status: None,
        };
        app.hydrate_project_samples();
        app
    }

    #[inline]
    pub const fn project(&self) -> &Project {
        self.doc.project()
    }

    #[inline]
    pub const fn revision(&self) -> u64 {
        self.doc.revision()
    }

    #[inline]
    pub fn dirty(&self) -> bool {
        self.doc.dirty()
    }

    /// Compile the current [`Project`] (including live performance overrides) into an executable [`ScoreWindow`].
    #[inline]
    pub fn compile_score(&self) -> Result<ScoreWindow> {
        compile_graph_project_with_live(self.doc.project(), Some(&self.live_values))
    }

    /// Compile the active isolated [`AuditionPlan`] when `transport.audition_node` is armed.
    pub fn compile_active_audition(&self) -> Result<Option<AuditionPlan>> {
        self.transport
            .audition_node
            .map(|nid| compile_audition_plan(self.doc.project(), nid))
            .transpose()
    }

    /// Commit `node_id` as the Cluster Hub (`center_id`), updating `active_section` when committing onto a `Section`.
    #[inline]
    pub fn commit_center(&mut self, node_id: NodeId) {
        self.nav.commit_node(node_id, self.doc.project());
    }

    /// Read a base `[0.0, 1.0]` normalized parameter value from the graph.
    pub fn read_param_norm(&self, target: ParamTarget) -> Option<f32> {
        let spec = apply::leaf_ops::resolve_param_spec(self.doc.project(), target).ok()?;
        radial::read_sculpt_norm(
            self.doc.project(),
            radial::SculptTarget::Param(target),
            spec.scale,
        )
        .ok()
    }

    /// Canonical mode badge string (`SHEET`, `RADIAL`, `JAM`, `DRAWER`, or `CLUSTER`).
    pub fn mode_name(&self) -> &'static str {
        if self.sheet.is_some() {
            "SHEET"
        } else if self.radial.is_some() {
            "RADIAL"
        } else if self.jam.is_open() {
            "JAM"
        } else if self.leaf.is_open() && self.nav.focus_pane == FocusPane::Drawer {
            "DRAWER"
        } else {
            "CLUSTER"
        }
    }

    /// Apply a typed [`Action`] with optional optimistic concurrency check (`expected_revision`).
    pub fn apply_checked(
        &mut self,
        expected_revision: Option<u64>,
        action: Action,
    ) -> Result<AppOutcome> {
        if let Some(exp) = expected_revision {
            let cur = self.doc.revision();
            ensure!(
                exp == cur,
                "Revision conflict: expected {exp}, current {cur}"
            );
        }
        self.apply(action)
    }

    /// Apply a typed [`Action`].
    pub fn apply(&mut self, action: Action) -> Result<AppOutcome> {
        apply::execute_action(self, action)
    }

    /// Route a single interactive [`KeyEvent`] (`sustain = true` for physical key press/release).
    pub fn handle_key(&mut self, key: KeyEvent) -> AppOutcome {
        router::dispatch_decoded_key(
            self,
            DecodedKey {
                event: key,
                sustain: true,
            },
        )
    }

    /// Replay a validated zero-delimiter [`KeySequence`] (`--key-script`, `--ctl keys`, MCP).
    pub fn handle_key_sequence(&mut self, sequence: &KeySequence) -> AppOutcome {
        let mut combined = self.empty_outcome();
        for &decoded in sequence.decoded() {
            let step_out = router::dispatch_decoded_key(self, decoded);
            combined.merge(step_out);
            if combined.quit {
                break;
            }
        }
        combined
    }

    /// Route an incoming hardware [`MidiMessage`] through MIDI Learn, profile/user mappings,
    /// performance pad modes, MMC transport, and live notes.
    pub fn handle_midi(&mut self, msg: MidiMessage) -> AppOutcome {
        let (resolved, learned_changed) = {
            let ctx = MidiDispatchCtx {
                project: self.doc.project(),
                focus: self.nav.focus,
                center_id: self.nav.center_id,
                pickup_enabled: self.config.midi_pickup,
                pad_mode: self.config.midi_pad_mode,
            };
            self.midi.process_message_in_ctx(msg, &ctx)
        };
        if learned_changed {
            self.config.midi_mappings = self.midi.bindings.clone();
            let _ = self.host_io.save_user_config(&self.config);
        }

        let mut out = self.empty_outcome();
        for ev in resolved {
            match ev {
                midi::ResolvedMidiEvent::SetParamNorm { target, norm } => {
                    out.merge(self.run_or_banner(Action::SetParam {
                        target,
                        value: ParamValueInput::Norm(norm),
                    }));
                }
                midi::ResolvedMidiEvent::NudgeParam { target, delta } => {
                    if let Ok(spec) =
                        apply::leaf_ops::resolve_param_spec(self.doc.project(), target)
                    {
                        let cur = radial::read_sculpt_norm(
                            self.doc.project(),
                            radial::SculptTarget::Param(target),
                            spec.scale,
                        )
                        .unwrap_or(spec.default_norm);
                        let next = spec.scale.nudge(cur, delta, false);
                        out.merge(self.run_or_banner(Action::SetParam {
                            target,
                            value: ParamValueInput::Norm(next),
                        }));
                    }
                }
                midi::ResolvedMidiEvent::SetNodeMute { node, muted } => {
                    let next = muted.unwrap_or_else(|| {
                        !self.doc.project().graph.node(node).is_some_and(|n| n.muted)
                    });
                    out.merge(self.run_or_banner(Action::SetNodeMute { node, muted: next }));
                }
                midi::ResolvedMidiEvent::SetNodeSolo { node, solo } => {
                    let next = solo.unwrap_or_else(|| {
                        !self.doc.project().graph.node(node).is_some_and(|n| n.solo)
                    });
                    out.merge(self.run_or_banner(Action::SetNodeSolo { node, solo: next }));
                }
                midi::ResolvedMidiEvent::Transport(action) => match action {
                    MidiTransportAction::PlayPause => {
                        let next = !self.transport.playing;
                        out.merge(self.run_or_banner(Action::SetPlay { playing: next }));
                    }
                    MidiTransportAction::Stop => {
                        out.merge(self.run_or_banner(Action::SetPlay { playing: false }));
                        out.merge(self.run_or_banner(Action::SeekStep { step: 0 }));
                    }
                    MidiTransportAction::ToggleVamp => {
                        let next = !self.transport.vamp;
                        out.merge(self.run_or_banner(Action::SetVamp { enabled: next }));
                    }
                    MidiTransportAction::ToggleFollow => {
                        let next = !self.transport.follow;
                        out.merge(self.run_or_banner(Action::SetFollow { enabled: next }));
                    }
                    MidiTransportAction::ToggleRecord => {
                        out.merge(self.run_or_banner(Action::ToggleAudioRecord { armed: None }));
                    }
                    MidiTransportAction::ToggleAudition => {
                        let next = if self.transport.audition_node.is_some() {
                            None
                        } else {
                            resolve_endpoint_audition_target(self.doc.project(), self.nav.focus)
                                .or(Some(self.nav.center_id))
                        };
                        out.merge(self.run_or_banner(Action::AuditionNode { node: next }));
                    }
                    MidiTransportAction::CueSection(idx) => {
                        let tl = walk_score_with_live(self.doc.project(), Some(&self.live_values));
                        if let Some(sp) = tl.spans.get(usize::from(idx)) {
                            out.merge(self.run_or_banner(Action::CueSection {
                                section: Some(sp.section_id),
                                pass: Some(sp.pass),
                            }));
                        }
                    }
                },
                midi::ResolvedMidiEvent::LiveNoteOn {
                    channel,
                    note,
                    velocity,
                } => {
                    out.merge(router::leaf_jam_exec::route_midi_note(
                        self,
                        channel,
                        note,
                        Some(velocity),
                    ));
                }
                midi::ResolvedMidiEvent::LiveNoteOff { channel, note } => {
                    out.merge(router::leaf_jam_exec::route_midi_note(
                        self, channel, note, None,
                    ));
                }
            }
        }
        out
    }

    /// Compute the semantic bi-directional hardware [`MidiFeedback`] state for the active controller profile.
    pub fn midi_feedback_frame(&self) -> Vec<MidiFeedback> {
        let timeline = walk_score_with_live(self.doc.project(), Some(&self.live_values));
        let mut held_notes: Vec<u8> = self
            .jam
            .held
            .values()
            .flat_map(|v| v.midi_notes.iter().copied())
            .collect();
        held_notes.sort_unstable();
        held_notes.dedup();
        self.midi.build_feedback_snapshot(
            self.doc.project(),
            &timeline,
            self.nav.focus,
            self.nav.center_id,
            self.transport.playing,
            self.transport.vamp,
            self.transport.record_armed,
            self.transport.audition_node.is_some(),
            self.transport.cued_section,
            self.transport.step,
            self.config.midi_pad_mode,
            &held_notes,
        )
    }

    /// Drain only newly changed [`MidiFeedback`] events (plus one-time `InitDawMode` on `ArturiaDaw`).
    pub fn poll_midi_feedback(&mut self) -> Vec<MidiFeedback> {
        let snap = self.midi_feedback_frame();
        self.midi.diff_feedback(snap)
    }

    /// Persist the active controller [`MidiProfile`] (merged with learned user bindings) via `HostIo`.
    pub fn save_midi_profile(&self, path: &Path) -> Result<()> {
        let merged = self.midi.export_merged_profile();
        let bytes = merged.to_json_bytes()?;
        self.host_io
            .write_atomic(path, MAX_MIDI_PROFILE_BYTES, &bytes)
    }

    /// Load and activate a custom `.midi.json` [`MidiProfile`] via `HostIo` and persist `config`.
    pub fn load_midi_profile(&mut self, path: &Path) -> Result<()> {
        let bytes = self.host_io.read_bounded(path, MAX_MIDI_PROFILE_BYTES)?;
        let profile = MidiProfile::from_json_bytes(&bytes)?;
        self.config.midi_profile = profile.id.clone();
        self.config.midi_profile_path = Some(path.to_path_buf());
        self.midi.set_profile(profile);
        let _ = self.host_io.save_user_config(&self.config);
        Ok(())
    }

    /// Advance the headless transport clock by a musical duration (`"2 bars"`, `"4 beats"`, `"16 steps"`).
    pub fn advance(&mut self, duration_text: &str) -> Result<u64> {
        let tl = walk_score_with_live(self.doc.project(), Some(&self.live_values));
        let prev_step = self.transport.step;
        let delta = if self.transport.vamp {
            let ts = tl
                .span_at_step(prev_step)
                .or_else(|| tl.find_section_span(self.nav.active_section, None))
                .map(|sp| sp.resolved.time_signature)
                .or_else(|| {
                    self.doc
                        .project()
                        .resolve_section(self.nav.active_section)
                        .ok()
                        .map(|r| r.time_signature)
                })
                .unwrap_or(self.doc.project().meta.time_signature);
            parse_duration_in(duration_text, ts)?
        } else {
            parse_duration_on_bar_map(duration_text, &tl.bar_map, prev_step)?
        };

        self.transport.step = prev_step.saturating_add(delta);
        if let Some((cued_sid, cued_pass)) = self.transport.cued_section.take() {
            if let Some(sp) = tl.find_section_span(cued_sid, cued_pass) {
                self.transport.step = sp.start_step;
                self.nav.active_section = cued_sid;
            }
        } else if self.transport.vamp {
            if let Some(sp) = tl
                .span_at_step(prev_step)
                .or_else(|| tl.find_section_span(self.nav.active_section, None))
            {
                let span_len = sp.steps.max(1);
                let rel = prev_step
                    .saturating_sub(sp.start_step)
                    .saturating_add(delta)
                    % span_len;
                self.transport.step = sp.start_step.saturating_add(rel);
                self.nav.active_section = sp.section_id;
            }
        } else if self.transport.follow {
            if let Some(sp) = tl.span_at_step(self.transport.step) {
                self.nav.active_section = sp.section_id;
            }
        }
        Ok(self.transport.step)
    }

    /// Project an immutable [`WorkspaceView`] frame snapshot for `cadence-gui` or headless inspection.
    #[inline]
    pub fn workspace_view(&self, telemetry: &AudioTelemetry) -> WorkspaceView {
        view::projector::project_workspace(self, telemetry)
    }

    pub(crate) fn open_sheet_request(&mut self, req: SheetRequest) {
        use sheet::{builders, catalogs};
        self.sheet = Some(match req {
            SheetRequest::Settings => {
                builders::build_settings_sheet(0, &self.config, &self.midi, self.host_io.as_ref())
            }
            SheetRequest::Devices => {
                builders::build_devices_sheet(0, &self.config, &self.midi, self.host_io.as_ref())
            }
            SheetRequest::SampleBrowser { target_sampler } => catalogs::build_browser_sheet(
                0,
                target_sampler,
                self.doc.project_path(),
                &self.config,
                self.host_io.as_ref(),
            ),
            SheetRequest::PresetBrowser => catalogs::build_browser_sheet(
                1,
                None,
                self.doc.project_path(),
                &self.config,
                self.host_io.as_ref(),
            ),
            SheetRequest::FileHub => {
                catalogs::build_file_hub_sheet(self.doc.project_path(), &self.config)
            }
            SheetRequest::Macros => catalogs::build_macros_sheet(self.doc.project()),
            SheetRequest::CommandPalette => {
                catalogs::build_command_palette_sheet(self.doc.project())
            }
            SheetRequest::Help => catalogs::build_help_sheet(),
        });
    }

    pub(crate) fn load_sample_via_host(&self, path_or_label: &str) -> Result<Arc<SampleData>> {
        let lib = self
            .host_io
            .discover_samples(&[], self.doc.project_path(), &self.config);
        if let Some(resolved) = lib.resolve_path_with(path_or_label, |p| self.host_io.is_file(p)) {
            return self
                .host_io
                .load_sample_file(&resolved, Some(path_or_label.to_string()));
        }
        if let Some(proj_dir) = self.doc.project_path().and_then(Path::parent) {
            let rel = proj_dir.join(path_or_label);
            if self.host_io.is_file(&rel) {
                return self
                    .host_io
                    .load_sample_file(&rel, Some(path_or_label.to_string()));
            }
        }
        let direct = Path::new(path_or_label);
        if self.host_io.is_file(direct) {
            return self
                .host_io
                .load_sample_file(direct, Some(path_or_label.to_string()));
        }
        bail!("Sample not found: {path_or_label}")
    }

    pub(crate) fn hydrate_project_samples(&mut self) {
        let sampler_paths: Vec<(NodeId, String)> = self
            .doc
            .project()
            .graph
            .nodes()
            .iter()
            .filter_map(|(&nid, n)| match &n.body {
                NodeBody::Sampler(sm) => sm.path.as_ref().map(|p| (nid, p.clone())),
                _ => None,
            })
            .collect();
        for (nid, path) in sampler_paths {
            if let Ok(sample) = self.load_sample_via_host(&path) {
                self.doc.install_sample_non_undoable(nid, sample);
            }
        }
    }

    pub(crate) fn reset_transient_for_new_project(&mut self, start_section: NodeId) {
        self.nav = NavState::new(start_section);
        self.radial = None;
        self.leaf.close();
        self.jam.open = false;
        self.jam.held.clear();
        self.sheet = None;
        self.live_values.clear();
        self.transport = TransportState::default();
    }

    pub(crate) fn empty_outcome(&self) -> AppOutcome {
        AppOutcome {
            revision: self.doc.revision(),
            dirty: self.doc.dirty(),
            ..AppOutcome::default()
        }
    }

    pub(crate) fn outcome_with_commands(&self, commands: Vec<HostCommand>) -> AppOutcome {
        AppOutcome {
            revision: self.doc.revision(),
            dirty: self.doc.dirty(),
            commands,
            ..AppOutcome::default()
        }
    }

    pub(crate) fn run_or_banner(&mut self, action: Action) -> AppOutcome {
        if matches!(&action, Action::Save { path: None }) && self.doc.project_path().is_none() {
            self.status =
                Some("Save requires a destination path when project has not been saved yet".into());
            return self.outcome_with_commands(vec![HostCommand::PromptSaveProject]);
        }
        match self.apply(action) {
            Ok(out) => out,
            Err(err) => {
                self.status = Some(format!("{err:#}"));
                self.empty_outcome()
            }
        }
    }
}
